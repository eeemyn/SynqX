/*
 * Korrekturen am Empfangsteil von UxPlay. Die UxPlay-Quellen bleiben unverändert: Der Linker leitet die
 * betroffenen Aufrufe hierher um (--wrap, siehe CMakeLists.txt).
 *
 * 1. Kaputte Bild-Pakete
 *
 * UxPlay glaubt den Längen, die das Gerät im Bild-Datenstrom nennt: Eine falsche Länge für das ganze Paket
 * beendete den Dienst, eine falsche Länge für die Bild-Kopfdaten (VPS/SPS/PPS) ließ ihn hinter dem Paket
 * weiterlesen oder abstürzen. Auch ein Übertragungsfehler oder ein neues iOS könnte solche Pakete liefern.
 *
 * Alle Längen liest UxPlay mit den Funktionen aus byteutils.c. Hier wird jede mit der Größe des Pakets
 * verglichen; passt sie nicht, liest UxPlay eine unschädliche. Das Bild fehlt dann kurz, der Dienst läuft weiter.
 *
 * Reihenfolge je Paket (raop_rtp_mirror.c): byteutils_get_int(Kopf, 0) = Größe, danach je nach Art
 *   Bilddaten:          byteutils_get_int_be(Daten, Stelle) vor jeder Einheit
 *   Kopfdaten H.264:    byteutils_get_short_be(Daten, 6), dann (Daten, SPS-Länge + 9)
 *   Kopfdaten H.265:    dreimal byteutils_get_short_be(Stelle, 3), die erste Stelle ist Daten + 0x75
 *
 * 2. Trennen dauerte bis zu drei Sekunden
 *
 * Der Uhrabgleich fragt das Gerät nach der Zeit und wartet dann drei Sekunden. Kam das Ende der Verbindung, während
 * er auf die Antwort wartete, verpasste er das Signal zum Aufhören und schlief die drei Sekunden noch ab. So lange
 * stand der ganze Dienst, auch für ein Gerät, das sich gerade neu verbinden wollte. Das traf vor allem, wenn das
 * iPhone nicht mehr antwortet, etwa beim Wechsel vom WLAN ans Kabel.
 */
#include <pthread.h>
#include <stddef.h>
#include <stdint.h>

#define PACKET_MAX (32 * 1024 * 1024)
#define HEVC_START 0x75
#define PARAMS_MAX 1000   /* UxPlay hält 1024 Byte für die Kopfdaten samt Startzeichen bereit */

uint32_t __real_byteutils_get_int(unsigned char *b, int offset);
uint32_t __real_byteutils_get_int_be(unsigned char *b, int offset);
uint16_t __real_byteutils_get_short_be(unsigned char *b, int offset);
void __real_mirror_buffer_decrypt(void *buffer, unsigned char *input, unsigned char *output, int len);

/* Nur der Bild-Thread setzt die Größe. In den Ton-Threads bleibt sie -1 und nichts ändert sich. */
static __thread int size = -1;
static __thread const unsigned char *params;   /* Anfang der Kopfdaten, NULL = noch nicht gelesen */
static __thread int params_len;

/* ---- TESTFASSUNG: unbekannte Felder rund um eine Drehung ins Protokoll schreiben ---- */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <plist/plist.h>

static __thread int berichte = 0;
static __thread unsigned char alt[2][4];

static void drehtest_kopf(const unsigned char *b) {
    int art = b[4], neu = art < 2 && memcmp(alt[art], b + 4, 4);
    if (art == 1 || neu || (art != 0 && art != 5)) {
        char s[3 * 124 + 1];
        for (int i = 0; i < 124; i++) snprintf(s + 3 * i, 4, "%02x ", b[4 + i]);
        fprintf(stderr, "DREHTEST %ld kopf %s %s\n", (long) time(NULL), getenv("SYNQX_DREHTEST_B") ? "B" : "A", s);
        fflush(stderr);
    }
    if (art < 2) memcpy(alt[art], b + 4, 4);
    if (art == 1) berichte = 3;
}

void __real_plist_dict_set_item(plist_t node, const char *key, plist_t item);
void __wrap_plist_dict_set_item(plist_t node, const char *key, plist_t item) {
    if (key && !strcmp(key, "rotation") && getenv("SYNQX_DREHTEST_B")) plist_set_bool_val(item, 1);
    __real_plist_dict_set_item(node, key, item);
}

plist_err_t __real_plist_from_bin(const char *data, uint32_t len, plist_t *out);
plist_err_t __wrap_plist_from_bin(const char *data, uint32_t len, plist_t *out) {
    plist_err_t e = __real_plist_from_bin(data, len, out);
    /* nur die Berichte im Bild-Datenstrom, keine Anmeldedaten */
    if (size >= 0 && berichte > 0 && out && *out) {
        berichte--;
        char *xml = NULL;
        uint32_t n = 0;
        plist_to_xml(*out, &xml, &n);
        if (xml) {
            for (uint32_t i = 0; i < n; i++) if (xml[i] == '\n' || xml[i] == '\t') xml[i] = ' ';
            fprintf(stderr, "DREHTEST %ld bericht %.6000s\n", (long) time(NULL), xml);
            fflush(stderr);
            free(xml);
        }
    }
    return e;
}

uint32_t __wrap_byteutils_get_int(unsigned char *b, int offset) {
    uint32_t v = __real_byteutils_get_int(b, offset);
    if (offset == 0) {
        if (v > PACKET_MAX) v = 0;
        size = (int) v;
        params = NULL;
        params_len = 0;
        drehtest_kopf(b);
    }
    return v;
}

uint32_t __wrap_byteutils_get_int_be(unsigned char *b, int offset) {
    if (size >= 0 && offset > size - 4) return UINT32_MAX;
    uint32_t v = __real_byteutils_get_int_be(b, offset);
    /* eine leere Einheit am Ende: UxPlay läse ihr erstes Byte trotzdem */
    if (size >= 0 && v == 0 && offset == size - 4) return UINT32_MAX;
    return v;
}

uint16_t __wrap_byteutils_get_short_be(unsigned char *b, int offset) {
    if (size < 0) return __real_byteutils_get_short_be(b, offset);
    if (!params) params = offset == 3 ? b - HEVC_START : b;
    long start = (long) (b + offset + 2 - params);
    if (start > size) return 0;
    uint16_t v = __real_byteutils_get_short_be(b, offset);
    if (v > size - start || params_len + v > PARAMS_MAX) return 0;
    params_len += v;
    return v;
}

/* Bei einem leeren Paket schriebe UxPlay ein Byte hinter den Speicher, der dafür bereitsteht */
void __wrap_mirror_buffer_decrypt(void *buffer, unsigned char *input, unsigned char *output, int len) {
    if (len > 0) __real_mirror_buffer_decrypt(buffer, input, output, len);
}

void __real_raop_ntp_stop(void *ntp);
void __real_raop_ntp_destroy(void *ntp);

/* > 0: Ein Uhrabgleich soll enden. Wird vor dem Signal gesetzt, und der Uhrabgleich hält beim Nachsehen die
 * Sperre, die auch das Signal braucht: Entweder sieht er den Wunsch hier oder das Signal weckt ihn. */
static int stopping = 0;

void __wrap_raop_ntp_stop(void *ntp) {
    __atomic_add_fetch(&stopping, 1, __ATOMIC_SEQ_CST);
    __real_raop_ntp_stop(ntp);
    __atomic_sub_fetch(&stopping, 1, __ATOMIC_SEQ_CST);
}

void __wrap_raop_ntp_destroy(void *ntp) {
    __atomic_add_fetch(&stopping, 1, __ATOMIC_SEQ_CST);
    __real_raop_ntp_destroy(ntp);
    __atomic_sub_fetch(&stopping, 1, __ATOMIC_SEQ_CST);
}

/* Der Uhrabgleich ist der einzige, der so wartet. Neuere MinGW-Fassungen rufen dafür die 64-Bit-Variante auf. */
#ifdef HAVE_TIMEDWAIT64
#define TIMEDWAIT(prefix) prefix##pthread_cond_timedwait64
#define TIMESPEC struct _timespec64
#else
#define TIMEDWAIT(prefix) prefix##pthread_cond_timedwait
#define TIMESPEC struct timespec
#endif
int TIMEDWAIT(__real_)(pthread_cond_t *cond, pthread_mutex_t *mutex, const TIMESPEC *until);

int TIMEDWAIT(__wrap_)(pthread_cond_t *cond, pthread_mutex_t *mutex, const TIMESPEC *until) {
    if (__atomic_load_n(&stopping, __ATOMIC_SEQ_CST) > 0) return 0;
    return TIMEDWAIT(__real_)(cond, mutex, until);
}
