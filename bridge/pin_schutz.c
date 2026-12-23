/*
 * PIN-Schutz für den AirPlay-Dienst
 *
 * UxPlay fragt am iPhone zwar nach der PIN, prüft vor der Übertragung aber nicht, ob sie je eingegeben wurde:
 * Ein eigenes Programm im selben Netz konnte die Kopplung einfach weglassen, den letzten Schritt ohne den
 * zweiten schicken (der Sitzungsschlüssel besteht dann aus Nullen) oder die PIN beliebig oft raten. Kamen die
 * Schritte in falscher Reihenfolge, griff UxPlay ins Leere und der Dienst stürzte ab.
 *
 * Hier wird deshalb mitgeführt, was zwischen Gerät und PC wirklich passiert ist:
 *   - die Schritte der PIN-Kopplung gelten nur der Reihe nach
 *   - übertragen darf nur, wer sich mit einem gekoppelten Schlüssel ausgewiesen hat
 *   - nach mehreren falschen PINs gibt es eine wachsende Pause
 *
 * Die UxPlay-Quellen bleiben unverändert: Der Linker leitet die Aufrufe hierher um (--wrap, siehe
 * CMakeLists.txt). Alle kommen aus dem einen Server-Thread, es braucht keine Sperren.
 */

#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#include "pin_schutz.h"
#include "raop.h"
#include "httpd.h"
#include "pairing.h"

#define MAX_SESSIONS 16   /* UxPlay nimmt höchstens 12 Verbindungen an */
#define MAX_CONFIRMED 8
#define PK64_LEN 64
#define FREE_TRIES 5      /* so viele falsche PINs ohne Pause (Vertippen) */
#define PAUSE_FIRST 30    /* Sekunden */
#define PAUSE_MAX 600

typedef enum { STEP_NONE, STEP_STARTED, STEP_PROVED } step_t;

typedef struct {
    pairing_session_t *session;
    step_t step;
    bool trusted_key;     /* der im Handschlag genannte Schlüssel ist gekoppelt */
} state_t;

static bool enabled = false;
static bool (*is_known)(const char *pk) = NULL;
static void (*say)(const char *fmt, ...) = NULL;
static state_t states[MAX_SESSIONS];
/* Geräte, die in dieser Sitzung die PIN richtig eingegeben haben. Gespeichert werden sie erst beim Übertragen. */
static char confirmed[MAX_CONFIRMED][PK64_LEN];
static int next_confirmed = 0;
/* hat sich ausgewiesen und darf übertragen */
static pairing_session_t *verified = NULL;
static int wrong_pins = 0;
static time_t locked_until = 0;

/* Funktionen aus UxPlay */
int __real_httpd_set_connection_type(httpd_t *httpd, void *user_data, connection_type_t type);
int __real_pairing_session_handshake(pairing_session_t *s, const unsigned char ecdh_key[X25519_KEY_SIZE],
                                     const unsigned char ed_key[ED25519_KEY_SIZE]);
int __real_pairing_session_finish(pairing_session_t *s, const unsigned char signature[PAIRING_SIG_SIZE]);
void __real_pairing_session_destroy(pairing_session_t *s);
int __real_srp_new_user(pairing_session_t *s, pairing_t *p, const char *device_id, const char *pin,
                        const char **salt, int *len_salt, char **pk, int *len_pk);
int __real_srp_validate_proof(pairing_session_t *s, pairing_t *p, const unsigned char *A, int len_A,
                              unsigned char *proof, int proof_len);
int __real_srp_confirm_pair_setup(pairing_session_t *s, pairing_t *p, unsigned char *epk, unsigned char *auth_tag);

static time_t now_s(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return ts.tv_sec;
}

/* Merkzettel zu einer Verbindung, bei Bedarf neu. NULL = kein Platz (dann wird abgelehnt) */
static state_t *state_of(pairing_session_t *s) {
    state_t *empty = NULL;
    for (int i = 0; i < MAX_SESSIONS; i++) {
        if (states[i].session == s) return &states[i];
        if (!states[i].session && !empty) empty = &states[i];
    }
    if (empty) {
        memset(empty, 0, sizeof(*empty));
        empty->session = s;
    }
    return empty;
}

static bool trusted(const char *pk64) {
    for (int i = 0; i < MAX_CONFIRMED; i++) {
        if (confirmed[i][0] && !strcmp(confirmed[i], pk64)) return true;
    }
    return is_known && is_known(pk64);
}

void pin_guard_init(bool on, bool (*known)(const char *pk), void (*log)(const char *fmt, ...)) {
    enabled = on;
    is_known = known;
    say = log;
}

void pin_guard_saved(const char *pk) {
    for (int i = 0; i < MAX_CONFIRMED; i++) {
        if (!strcmp(confirmed[i], pk)) confirmed[i][0] = 0;
    }
}

bool pin_guard_allowed(void) {
    return !enabled || verified;
}

/* Neues Gerät übernimmt: Es muss sich selbst ausweisen */
int __wrap_httpd_set_connection_type(httpd_t *httpd, void *user_data, connection_type_t type) {
    if (type == CONNECTION_TYPE_RAOP) verified = NULL;
    return __real_httpd_set_connection_type(httpd, user_data, type);
}

int __wrap_pairing_session_handshake(pairing_session_t *s, const unsigned char ecdh_key[X25519_KEY_SIZE],
                                     const unsigned char ed_key[ED25519_KEY_SIZE]) {
    state_t *st = state_of(s);
    if (verified == s) verified = NULL;
    if (st) {
        char *pk64 = NULL;
        ed25519_pk_to_base64(ed_key, &pk64);
        st->trusted_key = pk64 && trusted(pk64);
        free(pk64);
    }
    return __real_pairing_session_handshake(s, ecdh_key, ed_key);
}

int __wrap_pairing_session_finish(pairing_session_t *s, const unsigned char signature[PAIRING_SIG_SIZE]) {
    int ret = __real_pairing_session_finish(s, signature);
    state_t *st = state_of(s);
    if (!ret && st && st->trusted_key) verified = s;
    return ret;
}

void __wrap_pairing_session_destroy(pairing_session_t *s) {
    for (int i = 0; i < MAX_SESSIONS; i++) {
        if (s && states[i].session == s) memset(&states[i], 0, sizeof(states[i]));
    }
    if (verified == s) verified = NULL;
    __real_pairing_session_destroy(s);
}

/* 1. Schritt: das Gerät möchte die PIN eingeben */
int __wrap_srp_new_user(pairing_session_t *s, pairing_t *p, const char *device_id, const char *pin,
                        const char **salt, int *len_salt, char **pk, int *len_pk) {
    state_t *st = state_of(s);
    if (!st) return -1;
    st->step = STEP_NONE;
    if (!enabled) {
        say("Kopplung abgelehnt: Die PIN ist ausgeschaltet");
        return -1;
    }
    if (locked_until > now_s()) {
        say("Kopplung abgelehnt: zu viele falsche PINs, wieder möglich in %d s", (int) (locked_until - now_s()));
        return -1;
    }
    int ret = __real_srp_new_user(s, p, device_id, pin, salt, len_salt, pk, len_pk);
    if (ret >= 0) st->step = STEP_STARTED;
    return ret;
}

/* 2. Schritt: das Gerät beweist, dass es die PIN kennt */
int __wrap_srp_validate_proof(pairing_session_t *s, pairing_t *p, const unsigned char *A, int len_A,
                              unsigned char *proof, int proof_len) {
    state_t *st = state_of(s);
    if (!st || st->step != STEP_STARTED) {
        say("Kopplung abgelehnt: Schritt 2 ohne Schritt 1");
        return -1;
    }
    st->step = STEP_NONE;
    /* Der Wert des Geräts darf modulo N nicht null sein, sonst wäre das Geheimnis ohne PIN bekannt. UxPlay merkt das,
     * greift danach aber ins Leere. Bei höchstens 256 Byte sind das nur 0 und N selbst (Anfang nach RFC 5054). */
    static const unsigned char n_start[16] = { 0xac, 0x6b, 0xdb, 0x41, 0x32, 0x4a, 0x9a, 0x9b,
                                               0xf1, 0x66, 0xde, 0x5e, 0x13, 0x89, 0x58, 0x2f };
    int zeros = 0;
    while (zeros < len_A && !A[zeros]) zeros++;
    if (len_A > 256 || zeros == len_A || (len_A == 256 && !memcmp(A, n_start, sizeof(n_start)))) {
        say("Kopplung abgelehnt: ungültiger Wert in Schritt 2");
        return -1;
    }
    /* auch parallel begonnene Kopplungen zählen gegen dieselbe Pause */
    if (locked_until > now_s()) return -1;
    int ret = __real_srp_validate_proof(s, p, A, len_A, proof, proof_len);
    if (ret >= 0) {
        st->step = STEP_PROVED;
        wrong_pins = 0;
        return ret;
    }
    if (++wrong_pins >= FREE_TRIES) {
        int pause = PAUSE_FIRST;
        for (int i = FREE_TRIES; i < wrong_pins && pause < PAUSE_MAX; i++) pause *= 2;
        if (pause > PAUSE_MAX) pause = PAUSE_MAX;
        locked_until = now_s() + pause;
        say("%d-mal eine falsche PIN, Kopplung für %d s gesperrt", wrong_pins, pause);
    }
    return ret;
}

/* 3. Schritt: Schlüssel austauschen, geschützt mit dem gemeinsamen Geheimnis aus Schritt 2 */
int __wrap_srp_confirm_pair_setup(pairing_session_t *s, pairing_t *p, unsigned char *epk, unsigned char *auth_tag) {
    state_t *st = state_of(s);
    if (!st || st->step != STEP_PROVED) {
        say("Kopplung abgelehnt: Schritt 3 ohne bestätigte PIN");
        return -1;
    }
    st->step = STEP_NONE;
    int ret = __real_srp_confirm_pair_setup(s, p, epk, auth_tag);
    char *user = NULL, *pk64 = NULL;
    if (ret > 0) get_pairing_session_client_data(s, &user, &pk64);
    if (pk64) {
        strncpy(confirmed[next_confirmed], pk64, PK64_LEN - 1);
        confirmed[next_confirmed][PK64_LEN - 1] = 0;
        next_confirmed = (next_confirmed + 1) % MAX_CONFIRMED;
        free(pk64);
    }
    return ret;
}
