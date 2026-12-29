/*
 * airplay-bridge – AirPlay-Empfänger für SynqX
 *
 * Nutzt den Protokollteil von UxPlay (lib/, GPL-3 / LGPL-2.1) und gibt alles,
 * was das iPhone schickt, als einfache Binär-Nachrichten auf stdout aus.
 * Die Rust-App startet dieses Programm, liest stdout und zeigt Bild/Ton an.
 * Diagnose-Meldungen gehen auf stderr.
 *
 * Nachrichtenformat (Little Endian):  u8 typ | u32 länge | nutzdaten[länge]
 *
 *   1  CLIENT     model\0name\0deviceid\0
 *   2  CODEC      u8 is_h265 | u16 breite | u16 höhe
 *   3  VIDEO      u64 ankunft_ns | u64 aufnahme_ns (iPhone) | Annex-B H.264/H.265 (SPS/PPS vor jedem IDR)
 *   4  PCM        s16 stereo interleaved, 44100 Hz
 *   5  VOLUME     f32 anteil 0..1 (iPhone-Lautstärke, 0 = stumm)
 *   6  CONNECTED  (leer)  erstes Verbindungsereignis
 *   7  DISCONNECT (leer)  letzte Verbindung beendet
 *   8  PIN        "1234"  PIN, die am iPhone eingegeben werden muss
 *   9  RESET      (leer)  Video beendet / neu starten
 *  10  READY      name    Dienst ist unter diesem Namen im Netzwerk sichtbar (kommt bei einer Umbenennung noch einmal)
 *  11  STALL      u8      1 = seit 5 s keine Rückmeldung vom iPhone (WLAN weg?), 0 = wieder da
 *  12  NEED_H265  (leer)  iPhone will H.265 schicken, Dienst läuft aber ohne --h265 (z. B. per USB-Kabel)
 *  14  LINK       u8      Weg der Verbindung, kommt vor CLIENT: 1 = USB-Kabel, 0 = WLAN/LAN;
 *                         2 = USB-Kabel abgezogen, die Verbindung wird gleich beendet
 *
 * Aufruf:  airplay-bridge --name NAME --data ORDNER [--pin] [--size BxH] [--fps N]
 *                          [--widths "iPhone18,1=2622;..."]
 *
 * Beendet sich, sobald stdin geschlossen wird (Rust-App beendet).
 */

#include <stdio.h>
#include <stdarg.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <stdbool.h>
#include <math.h>
#include <errno.h>
#include <time.h>
#include <pthread.h>
#include <unistd.h>
#include <sys/stat.h>

#ifdef _WIN32
#include <winsock2.h>
#include <io.h>
#include <fcntl.h>
#include <direct.h>
#include <windows.h>
#endif

#include <libavcodec/avcodec.h>
#include <libavutil/frame.h>
#include <libavutil/channel_layout.h>

#include "raop.h"
#include "stream.h"
#include "logger.h"
#include "crypto.h"
#include "dnssd.h"
#include "mdnsd/mdnsd.h"
#include "pin_schutz.h"
#include "leitung.h"
#include "ports.h"

enum {
    MSG_CLIENT = 1,
    MSG_CODEC = 2,
    MSG_VIDEO = 3,
    MSG_PCM = 4,
    MSG_VOLUME = 5,
    MSG_CONNECTED = 6,
    MSG_DISCONNECT = 7,
    MSG_PIN = 8,
    MSG_RESET = 9,
    MSG_READY = 10,
    MSG_STALL = 11,
    MSG_NEED_H265 = 12,
    MSG_ALIVE = 13, /* Lebenszeichen alle 2 s: die App erkennt daran, ob das Hilfsprogramm hängt */
    MSG_LINK = 14,
};

static pthread_mutex_t out_lock = PTHREAD_MUTEX_INITIALIZER;
static raop_t *raop = NULL;
static dnssd_t *dnssd = NULL;
static char data_dir[1024] = ".";
static char reg_file[1100] = "";
static volatile int open_connections = 0;
static volatile int missed_feedback = 0;
static volatile bool reset_httpd = false;
static volatile bool quit = false;
static double current_volume = 0.0; /* AirPlay-dB, -30..0 */

/* ------------------------------------------------------------------ */
/* Ausgabe                                                              */
/* ------------------------------------------------------------------ */

static void send_msg2(uint8_t type, const void *a, uint32_t alen, const void *b, uint32_t blen) {
    uint8_t hdr[5];
    uint32_t len = alen + blen;
    hdr[0] = type;
    hdr[1] = len & 0xff;
    hdr[2] = (len >> 8) & 0xff;
    hdr[3] = (len >> 16) & 0xff;
    hdr[4] = (len >> 24) & 0xff;
    pthread_mutex_lock(&out_lock);
    fwrite(hdr, 1, 5, stdout);
    if (alen) fwrite(a, 1, alen, stdout);
    if (blen) fwrite(b, 1, blen, stdout);
    fflush(stdout);
    pthread_mutex_unlock(&out_lock);
}

static void send_msg(uint8_t type, const void *data, uint32_t len) {
    send_msg2(type, data, len, NULL, 0);
}

static void logf_(const char *fmt, ...) {
    /* ganze Zeile auf einmal schreiben, damit sich Meldungen verschiedener Threads nicht mischen */
    char line[2048];
    int pos;
    va_list ap;
    va_start(ap, fmt);
    /* Uhrzeit mit Millisekunden, um Verzögerungen beim Verbinden zu messen */
    struct timespec ts;
    clock_gettime(CLOCK_REALTIME, &ts);
    time_t secs = ts.tv_sec;
    struct tm tmv;
#ifdef _WIN32
    localtime_s(&tmv, &secs);
#else
    localtime_r(&secs, &tmv);
#endif
    pos = snprintf(line, sizeof(line), "[bridge %02d:%02d:%02d.%03ld] ", tmv.tm_hour, tmv.tm_min, tmv.tm_sec, ts.tv_nsec / 1000000);
    if (pos < 0) pos = 0;
    int n = vsnprintf(line + pos, sizeof(line) - (size_t) pos - 2, fmt, ap);
    va_end(ap);
    if (n < 0) n = 0;
    pos += n;
    if (pos > (int) sizeof(line) - 2) pos = (int) sizeof(line) - 2;
    line[pos++] = '\n';
    line[pos] = 0;
    fwrite(line, 1, (size_t) pos, stderr);
    fflush(stderr);
}

static uint64_t now_ns(void) {
#ifdef _WIN32
    /* gleiche Uhr wie in der Rust-App (QueryPerformanceCounter) */
    LARGE_INTEGER c, f;
    QueryPerformanceCounter(&c);
    QueryPerformanceFrequency(&f);
    return (uint64_t) (c.QuadPart / f.QuadPart) * 1000000000ull +
           (uint64_t) (c.QuadPart % f.QuadPart) * 1000000000ull / (uint64_t) f.QuadPart;
#endif
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t) ts.tv_sec * 1000000000ull + (uint64_t) ts.tv_nsec;
}

/* ------------------------------------------------------------------ */
/* Ton: AAC-ELD / AAC-LC dekodieren -> PCM                              */
/* ------------------------------------------------------------------ */

static pthread_mutex_t audio_lock = PTHREAD_MUTEX_INITIALIZER;
static AVCodecContext *aac = NULL;
static AVPacket *pkt = NULL;
static AVFrame *frm = NULL;
static unsigned char audio_ct = 0;

static void audio_close(void) {
    if (aac) avcodec_free_context(&aac);
    aac = NULL;
}

static void audio_open(unsigned char ct) {
    audio_close();
    audio_ct = ct;
    /* AudioSpecificConfig wie in UxPlay: ct 8 = AAC-ELD (Spiegeln), ct 4 = AAC-LC */
    static const uint8_t eld[] = { 0xf8, 0xe8, 0x50, 0x00 };
    static const uint8_t lc[] = { 0x12, 0x10 };
    /* ct 2 = ALAC (reiner Ton, z. B. Musik-App): ALACSpecificConfig wie in UxPlay */
    static const uint8_t alac[] = {
        0x00, 0x00, 0x00, 0x24, 'a', 'l', 'a', 'c', 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x01, 0x60, 0x00, 0x10, 0x28, 0x0a, 0x0e, 0x02, 0x00, 0xff,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xac, 0x44 };
    const uint8_t *cfg;
    int cfg_len;
    enum AVCodecID id = AV_CODEC_ID_AAC;
    if (ct == 8) { cfg = eld; cfg_len = sizeof(eld); }
    else if (ct == 4) { cfg = lc; cfg_len = sizeof(lc); }
    else if (ct == 2) { cfg = alac; cfg_len = sizeof(alac); id = AV_CODEC_ID_ALAC; }
    else { logf_("Tonformat ct=%d wird nicht unterstützt", ct); return; }

    const AVCodec *codec = avcodec_find_decoder(id);
    if (!codec) { logf_("kein Ton-Decoder gefunden (ct=%d)", ct); return; }
    aac = avcodec_alloc_context3(codec);
    aac->extradata = av_mallocz(cfg_len + AV_INPUT_BUFFER_PADDING_SIZE);
    memcpy(aac->extradata, cfg, cfg_len);
    aac->extradata_size = cfg_len;
    aac->sample_rate = 44100;
    av_channel_layout_default(&aac->ch_layout, 2);
    if (avcodec_open2(aac, codec, NULL) < 0) {
        logf_("AAC-Decoder konnte nicht geöffnet werden");
        audio_close();
        return;
    }
    if (!pkt) pkt = av_packet_alloc();
    if (!frm) frm = av_frame_alloc();
    logf_("Ton: %s", ct == 8 ? "AAC-ELD" : ct == 4 ? "AAC-LC" : "ALAC");
}

static inline int16_t to_s16(float f) {
    if (f > 1.0f) f = 1.0f;
    if (f < -1.0f) f = -1.0f;
    return (int16_t) lrintf(f * 32767.0f);
}

static void audio_decode(const unsigned char *data, int len) {
    pthread_mutex_lock(&audio_lock);
    if (!aac) { pthread_mutex_unlock(&audio_lock); return; }
    pkt->data = (uint8_t *) data;
    pkt->size = len;
    if (avcodec_send_packet(aac, pkt) == 0) {
        while (avcodec_receive_frame(aac, frm) == 0) {
            int n = frm->nb_samples;
            int ch = frm->ch_layout.nb_channels;
            int16_t *out = malloc((size_t) n * 2 * sizeof(int16_t));
            if (!out) break;
            for (int i = 0; i < n; i++) {
                for (int c = 0; c < 2; c++) {
                    int src = (c < ch) ? c : 0;
                    float v = 0.0f;
                    switch (frm->format) {
                    case AV_SAMPLE_FMT_FLTP: v = ((float *) frm->extended_data[src])[i]; break;
                    case AV_SAMPLE_FMT_FLT:  v = ((float *) frm->extended_data[0])[i * ch + src]; break;
                    case AV_SAMPLE_FMT_S16P: v = ((int16_t *) frm->extended_data[src])[i] / 32768.0f; break;
                    case AV_SAMPLE_FMT_S16:  v = ((int16_t *) frm->extended_data[0])[i * ch + src] / 32768.0f; break;
                    case AV_SAMPLE_FMT_S32P: v = ((int32_t *) frm->extended_data[src])[i] / 2147483648.0f; break;
                    case AV_SAMPLE_FMT_S32:  v = ((int32_t *) frm->extended_data[0])[i * ch + src] / 2147483648.0f; break;
                    default: break;
                    }
                    out[i * 2 + c] = to_s16(v);
                }
            }
            send_msg(MSG_PCM, out, (uint32_t) n * 4);
            free(out);
        }
    }
    pthread_mutex_unlock(&audio_lock);
}

/* ------------------------------------------------------------------ */
/* Bekannte (gekoppelte) iPhones                                        */
/* ------------------------------------------------------------------ */

static bool pin_enabled = false;
static bool h265_enabled = false;

static bool key_known(const char *pk) {
    FILE *fp = fopen(reg_file, "r");
    if (!fp) return false;
    char line[2048];
    bool found = false;
    size_t n = strlen(pk);
    while (fgets(line, sizeof(line), fp)) {
        if (!strncmp(line, pk, n) && (line[n] == ',' || line[n] == '\n' || line[n] == '\r' || line[n] == 0)) {
            found = true;
            break;
        }
    }
    fclose(fp);
    return found;
}

/* ------------------------------------------------------------------ */
/* UxPlay-Callbacks                                                     */
/* ------------------------------------------------------------------ */

/* Weg der Verbindung: Adresse des zuletzt verbundenen Geräts (UxPlay meldet sie direkt vor conn_init im Log) */
static pthread_mutex_t link_lock = PTHREAD_MUTEX_INITIALIZER;
static char last_remote[64] = "";
static char client_remote[64] = "";
static volatile bool link_usb = false;

static void cb_conn_init(void *cls) {
    if (__sync_add_and_fetch(&open_connections, 1) == 1) send_msg(MSG_CONNECTED, NULL, 0);
}

static void cb_conn_destroy(void *cls) {
    if (__sync_sub_and_fetch(&open_connections, 1) <= 0) {
        open_connections = 0;
        send_msg(MSG_DISCONNECT, NULL, 0);
    }
}

static volatile int stalled = 0;

static void cb_conn_feedback(void *cls) {
    missed_feedback = 0;
    if (stalled) {
        stalled = 0;
        uint8_t v = 0;
        logf_("Rückmeldung vom iPhone wieder da");
        send_msg(MSG_STALL, &v, 1);
    }
}

static void cb_conn_reset(void *cls, int reason) {
    logf_("Verbindung zurückgesetzt (Grund %d)", reason);
    reset_httpd = true;
}

static void cb_video_reset(void *cls, reset_type_t type) {
    send_msg(MSG_RESET, NULL, 0);
}

/* Angeforderte Bildgröße (--size) */
static unsigned short size_w = 1920, size_h = 1080;

/* Längste Bildschirmseite je Modell (--widths), leer = für alle Geräte dieselbe Größe */
static const char *widths = "";

/* Gemeldete Bildschirmbreite je Gerät. iOS passt sein Bild in die gemeldete Fläche ein: Bei 2160x2160 käme ein
 * iPhone 17 Pro quer mit 2160 statt 2622 Pixeln an und wäre unscharf. Darum meldet der PC jedem Modell genau
 * dessen lange Seite. In der Höhe schickt iOS nie mehr als 2160 Zeilen, egal was gemeldet wird (Test 09.12.2026).
 * Unbekannte (neuere) Modelle bekommen das bisher größte Maß. Es darf nicht genau 4:3 ergeben (2880), sonst ließen
 * sich Fotos am iPad nicht mehr vom ganzen Bildschirm unterscheiden. */
static unsigned short display_width(const char *model) {
    if (!*widths) return size_w;
    unsigned w = line_width(widths, model);
    if (!w) w = model && !strncmp(model, "iPad", 4) ? 2752 : model && !strncmp(model, "iPhone", 6) ? 2868 : size_w;
    return w > size_w ? (unsigned short) w : size_w;
}

static void cb_report_client(void *cls, char *deviceid, char *model, char *name, bool *admit) {
    logf_("Verbindungsanfrage: %s (%s) id=%s", name ? name : "?", model ? model : "?", deviceid ? deviceid : "?");
    if (!pin_guard_allowed()) {
        logf_("abgelehnt: Das Gerät hat sich nicht mit einer bestätigten PIN ausgewiesen");
        *admit = false;
        return;
    }
    *admit = true;
    /* Das Gerät fragt die Bildschirmgröße (GET /info) erst nach dieser Anfrage ab */
    unsigned short w = display_width(model);
    raop_set_plist(raop, "width", w);
    logf_("gemeldete Bildschirmgröße: %ux%u", w, size_h);
    pthread_mutex_lock(&link_lock);
    snprintf(client_remote, sizeof(client_remote), "%s", last_remote);
    pthread_mutex_unlock(&link_lock);
    uint8_t usb = mdnsd_peer_usb(client_remote) == 1;
    link_usb = usb;
    logf_("Verbindung über %s (%s)", usb ? "USB-Kabel" : "WLAN/LAN", client_remote);
    send_msg(MSG_LINK, &usb, 1);
    char buf[1024];
    int n = snprintf(buf, sizeof(buf), "%s%c%s%c%s", model ? model : "", 0, name ? name : "", 0, deviceid ? deviceid : "");
    if (n > 0 && n < (int) sizeof(buf)) send_msg(MSG_CLIENT, buf, (uint32_t) n + 1);
}

static int cb_set_codec_and_size(void *cls, video_codec_t codec, unsigned short width_source,
                                 unsigned short height_source, unsigned short x_offset,
                                 unsigned short y_offset, unsigned short width, unsigned short height) {
    uint8_t b[5];
    b[0] = (codec == VIDEO_CODEC_H265);
    b[1] = width_source & 0xff; b[2] = width_source >> 8;
    b[3] = height_source & 0xff; b[4] = height_source >> 8;
    send_msg(MSG_CODEC, b, sizeof(b));
    logf_("Video: %s %ux%u", b[0] ? "H.265" : "H.264", width_source, height_source);
    return 0;
}

static void cb_video_process(void *cls, raop_ntp_t *ntp, video_decode_struct *data) {
    line_thread_priority();
    /* Ankunftszeit (QPC-Uhr) und Aufnahmezeit am iPhone: damit kann die App gleichmäßig anzeigen */
    uint64_t t = now_ns();
    uint64_t r = data->ntp_time_remote;
    uint8_t ts[16];
    for (int i = 0; i < 8; i++) {
        ts[i] = (t >> (8 * i)) & 0xff;
        ts[8 + i] = (r >> (8 * i)) & 0xff;
    }
    send_msg2(MSG_VIDEO, ts, 16, data->data, (uint32_t) data->data_len);
}

static void cb_audio_get_format(void *cls, unsigned char *ct, unsigned short *spf, bool *usingScreen,
                                bool *isMedia, uint64_t *audioFormat) {
    pthread_mutex_lock(&audio_lock);
    audio_open(*ct);
    pthread_mutex_unlock(&audio_lock);
}

static void cb_audio_process(void *cls, raop_ntp_t *ntp, audio_decode_struct *data) {
    if (data->ct != audio_ct) {
        pthread_mutex_lock(&audio_lock);
        audio_open(data->ct);
        pthread_mutex_unlock(&audio_lock);
    }
    audio_decode(data->data, data->data_len);
}

static void cb_audio_flush(void *cls) {
    pthread_mutex_lock(&audio_lock);
    if (aac) avcodec_flush_buffers(aac);
    pthread_mutex_unlock(&audio_lock);
}

static void cb_video_flush(void *cls) {}
static void cb_video_pause(void *cls) {}
static void cb_video_resume(void *cls) {}

static double cb_get_client_volume(void *cls) { return current_volume; }

static void cb_audio_set_volume(void *cls, float volume) {
    float frac;
    if (volume <= -144.0f || volume <= -30.0f) frac = 0.0f;
    else if (volume >= 0.0f) frac = 1.0f;
    else frac = (30.0f + volume) / 30.0f;
    current_volume = volume;
    send_msg(MSG_VOLUME, &frac, 4);
}

static void cb_display_pin(void *cls, char *pin) {
    logf_("PIN wird angezeigt"); /* die PIN selbst nicht ins Protokoll (landet im Fehlerbericht) */
    send_msg(MSG_PIN, pin, (uint32_t) strlen(pin));
}

static void cb_register_client(void *cls, const char *device_id, const char *pk, const char *name) {
    FILE *fp = fopen(reg_file, "a");
    if (!fp) {
        logf_("Kopplung lässt sich nicht speichern, das iPhone fragt nächstes Mal wieder nach der PIN: %s", strerror(errno));
        return;
    }
    char clean[256];
    int j = 0;
    for (int i = 0; name && name[i] && j < 250; i++) {
        if (name[i] != '\n' && name[i] != '\r' && name[i] != ',') clean[j++] = name[i];
    }
    clean[j] = 0;
    fprintf(fp, "%s,%s,%s\n", pk, device_id ? device_id : "", clean);
    if (fclose(fp) == 0 && pk) pin_guard_saved(pk);
    logf_("neues iPhone gekoppelt: %s", clean);
}

static bool cb_check_register(void *cls, const char *pk) {
    return key_known(pk);
}

static const char *cb_passwd(void *cls, int *len) {
    /* Kein zusaetzliches Digest-Passwort: Die PIN-Kopplung (pair-setup-pin)
       sichert die Verbindung bereits ab. Mit len=-2 ruft UxPlay sonst beim
       zweiten SETUP pairing_digest_verify(..., NULL) auf -> Absturz in strlen. */
    *len = 0;
    return NULL;
}

static int log_level = LOGGER_INFO;

/* Das iPhone meldet jede Sekunde, wie es ihm beim Senden geht (Bildrate, Datenrate …). Alle 10 s ins Protokoll:
 * Bei niedriger Bildrate sieht man so, ob sie vom iPhone, vom WLAN oder vom PC kommt. */
static void log_client_report(const char *xml) {
    static uint64_t last = 0;
    uint64_t now = now_ns();
    if (last && now - last < 10000000000ull) return;
    last = now;
    char line[1500];
    if (line_report(xml, line, sizeof(line))) logf_("Angaben vom Gerät: %s", line);
}

static void cb_log(void *cls, int level, const char *msg) {
    if (msg && !strncmp(msg, "<?xml", 5)) {
        log_client_report(msg);
        return;
    }
    if (level <= log_level) logf_("%s", msg);
    if (msg && !strncmp(msg, "Remote: ", 8)) {
        pthread_mutex_lock(&link_lock);
        snprintf(last_remote, sizeof(last_remote), "%s", msg + 8);
        last_remote[strcspn(last_remote, " \r\n")] = 0;
        pthread_mutex_unlock(&link_lock);
    }
    /* UxPlay meldet so, dass das iPhone kein H.264 schickt (iOS 27 per USB-Kabel schickt H.265),
       Feature-Bit 42 aber fehlt: App Bescheid geben, damit sie den Dienst mit H.265 neu startet */
    if (msg && strstr(msg, "SupportsScreenMultiCodec")) send_msg(MSG_NEED_H265, NULL, 0);
}

#ifdef _WIN32
static LONG WINAPI crash_handler(EXCEPTION_POINTERS *e) {
    HMODULE mod = NULL;
    void *addr = e->ExceptionRecord->ExceptionAddress;
    GetModuleHandleExA(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                       (LPCSTR) addr, &mod);
    char name[MAX_PATH] = "?";
    if (mod) GetModuleFileNameA(mod, name, sizeof(name));
    fprintf(stderr, "[bridge] ABSTURZ: Code 0x%08lx bei %p (%s + 0x%llx)\n",
            (unsigned long) e->ExceptionRecord->ExceptionCode, addr, name,
            (unsigned long long) ((char *) addr - (char *) mod));
    fflush(stderr);
    return EXCEPTION_CONTINUE_SEARCH;
}
#endif

/* ------------------------------------------------------------------ */
/* Start                                                                */
/* ------------------------------------------------------------------ */

static void load_or_create_mac(char out[18]) {
    char path[1100];
    snprintf(path, sizeof(path), "%s/mac.txt", data_dir);
    FILE *fp = fopen(path, "r");
    if (fp) {
        if (fgets(out, 18, fp) && strlen(out) == 17) { fclose(fp); return; }
        fclose(fp);
    }
    unsigned char r[6];
    get_random_bytes(r, 6);
    r[0] = (r[0] & ~0x01) | 0x02; /* lokal verwaltete Adresse */
    snprintf(out, 18, "%02x:%02x:%02x:%02x:%02x:%02x", r[0], r[1], r[2], r[3], r[4], r[5]);
    fp = fopen(path, "w");
    if (fp) { fprintf(fp, "%s\n", out); fclose(fp); }
}

/* Feste PIN pro Installation (zufällig beim ersten Start erzeugt).
 * Eine feste PIN ist nötig, weil UxPlay eine zufällige PIN nach dem ersten
 * Versuch verwirft: jeder weitere Versuch würde sonst scheitern. */
static unsigned short load_or_create_pin(void) {
    char path[1100];
    snprintf(path, sizeof(path), "%s/pin.txt", data_dir);
    FILE *fp = fopen(path, "r");
    unsigned int pin = 0;
    if (fp) {
        if (fscanf(fp, "%u", &pin) == 1 && pin >= 1000 && pin <= 9999) { fclose(fp); return (unsigned short) pin; }
        fclose(fp);
    }
    unsigned char r[2];
    get_random_bytes(r, 2);
    pin = 1000 + ((r[0] << 8 | r[1]) % 9000);
    fp = fopen(path, "w");
    if (fp) { fprintf(fp, "%u\n", pin); fclose(fp); }
    return (unsigned short) pin;
}

/* Port der letzten Sitzung: iPhones merken sich Adresse und Port des PCs. Bleibt der Port nach einem Neustart
 * des Dienstes gleich, klappt das Verbinden sofort, auch wenn die neue Ankündigung im WLAN verloren ging. */
static unsigned short load_port(void) {
    char path[1100];
    unsigned int p = 0;
    snprintf(path, sizeof(path), "%s/port.txt", data_dir);
    FILE *fp = fopen(path, "r");
    if (!fp) return 0;
    if (fscanf(fp, "%u", &p) != 1 || p < 1024 || p > 65535) p = 0;
    fclose(fp);
#ifndef _WIN32
    if (p < PORT_FIRST || p > PORT_LAST) p = 0; /* vor 2.2.0 irgendein Port, den die Firewall nicht durchließ */
#endif
#ifdef _WIN32
    /* UxPlay öffnet den Port mit SO_REUSEADDR. Unter Windows ginge das auch, wenn ihn gerade ein anderes
     * Programm benutzt, und Verbindungen landeten irgendwo. Darum vorher ausschließlich probieren. */
    if (p) {
        SOCKET s = socket(AF_INET, SOCK_STREAM, 0);
        BOOL one = TRUE;
        struct sockaddr_in a;
        memset(&a, 0, sizeof(a));
        a.sin_family = AF_INET;
        a.sin_port = htons((unsigned short) p);
        a.sin_addr.s_addr = htonl(INADDR_ANY);
        if (s == INVALID_SOCKET) return 0;
        setsockopt(s, SOL_SOCKET, SO_EXCLUSIVEADDRUSE, (const char *) &one, sizeof(one));
        if (bind(s, (struct sockaddr *) &a, sizeof(a))) p = 0;
        closesocket(s);
    }
#endif
    return (unsigned short) p;
}

static void save_port(unsigned short port) {
    char path[1100];
    snprintf(path, sizeof(path), "%s/port.txt", data_dir);
    FILE *fp = fopen(path, "w");
    if (fp) { fprintf(fp, "%u\n", port); fclose(fp); }
}

static void *stdin_watch(void *arg) {
    char buf[256];
    while (fread(buf, 1, sizeof(buf), stdin) > 0) {}
    quit = true; /* App wurde beendet */
    /* Normal ist hier nach gut einer Sekunde Schluss. Hängt irgendwo etwas, trotzdem gehen: sonst hielte der
     * verwaiste Dienst Port und Namen fest, und der nächste Start käme nicht mehr durch. */
    usleep(4000 * 1000);
    _exit(0);
    return NULL;
}

/* Platz im Namensteil neben „AABBCCDDEEFF@“ (63 Byte sind erlaubt). Ist er länger, taucht der PC am iPhone nicht auf. */
#define NAME_MAX_BYTES 50

/* Name für die Liste am iPhone: höchstens NAME_MAX_BYTES Byte, nie mitten in einem Zeichen abgeschnitten.
 * `nr` > 1 hängt „ (2)“ an, wenn ein anderer PC im Netz schon so heißt. */
static void fit_name(char *out, size_t out_len, const char *name, int nr) {
    char tail[16] = "";
    if (nr > 1) snprintf(tail, sizeof(tail), " (%d)", nr);
    size_t max = NAME_MAX_BYTES - strlen(tail), n = strlen(name);
    if (n > max) {
        n = max;
        while (n > 0 && ((unsigned char) name[n] & 0xc0) == 0x80) n--;
    }
    while (n > 0 && name[n - 1] == ' ') n--;
    /* „.local“ hat für UxPlay eine eigene Bedeutung */
    if (n == 0 || strstr(name, ".local")) {
        name = "SynqX";
        n = strlen(name);
    }
    snprintf(out, out_len, "%.*s%s", (int) n, name, tail);
}

static int hexval(char c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}

int main(int argc, char *argv[]) {
    const char *name = "SynqX";
    static char name_utf8[256];
    unsigned short width = 1920, height = 1080, fps = 60;

    for (int i = 1; i < argc; i++) {
        if (!strcmp(argv[i], "--name") && i + 1 < argc) name = argv[++i];
        else if (!strcmp(argv[i], "--name-hex") && i + 1 < argc) {
            /* UTF-8-Name (hat Vorrang vor --name, siehe Rust-App) */
            const char *h = argv[++i];
            size_t k = 0;
            while (h[0] && h[1] && k + 1 < sizeof(name_utf8)) {
                int a = hexval(h[0]), b = hexval(h[1]);
                if (a < 0 || b < 0) { k = 0; break; }
                name_utf8[k++] = (char) (a * 16 + b);
                h += 2;
            }
            name_utf8[k] = 0;
            if (k > 0) name = name_utf8;
        }
        else if (!strcmp(argv[i], "--data") && i + 1 < argc) snprintf(data_dir, sizeof(data_dir), "%s", argv[++i]);
        else if (!strcmp(argv[i], "--pin")) pin_enabled = true;
        else if (!strcmp(argv[i], "--h265")) h265_enabled = true;
        else if (!strcmp(argv[i], "--debug")) log_level = LOGGER_DEBUG;
        else if (!strcmp(argv[i], "--widths") && i + 1 < argc) widths = argv[++i];
        else if (!strcmp(argv[i], "--fps") && i + 1 < argc) fps = (unsigned short) atoi(argv[++i]);
        else if (!strcmp(argv[i], "--size") && i + 1 < argc) {
            unsigned w = 0, h = 0;
            if (sscanf(argv[++i], "%ux%u", &w, &h) == 2 && w && h) { width = w; height = h; }
        }
    }

#ifdef _WIN32
    SetUnhandledExceptionFilter(crash_handler);
    _setmode(_fileno(stdout), _O_BINARY);
    _setmode(_fileno(stdin), _O_BINARY);
    _mkdir(data_dir);
#else
    mkdir(data_dir, 0700);
#endif
    setvbuf(stdout, NULL, _IOFBF, 1 << 20);
    line_process_priority(logf_);
    snprintf(reg_file, sizeof(reg_file), "%s/gekoppelte_iphones.txt", data_dir);

    char mac[18];
    load_or_create_mac(mac);
    char hw[6];
    for (int i = 0; i < 6; i++) hw[i] = (char) strtol(mac + 3 * i, NULL, 16);

    char shown[NAME_MAX_BYTES + 1];
    int name_nr = 1;
    fit_name(shown, sizeof(shown), name, name_nr);

    int err = 0;
    dnssd = dnssd_init(shown, (int) strlen(shown), hw, 6, pin_enabled ? 1 : 0, &err);
    if (err || !dnssd) { logf_("dnssd_init fehlgeschlagen (%d)", err); return 1; }
    /* Funktionen wie UxPlay im reinen Spiegel-Modus (ohne HLS) */
    const int on[] = { 1, 2, 5, 6, 7, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 25, 28, 30 };
    for (int b = 0; b < 32; b++) dnssd_set_airplay_features(dnssd, b, 0);
    for (size_t k = 0; k < sizeof(on) / sizeof(on[0]); k++) dnssd_set_airplay_features(dnssd, on[k], 1);
    dnssd_set_airplay_features(dnssd, 27, pin_enabled ? 1 : 0); /* Legacy-Pairing für PIN */
    dnssd_set_airplay_features(dnssd, 42, h265_enabled ? 1 : 0); /* SupportsScreenMultiCodec: H.265 */

    raop_callbacks_t cbs;
    memset(&cbs, 0, sizeof(cbs));
    cbs.conn_init = cb_conn_init;
    cbs.conn_destroy = cb_conn_destroy;
    cbs.conn_reset = cb_conn_reset;
    cbs.conn_feedback = cb_conn_feedback;
    cbs.audio_process = cb_audio_process;
    cbs.video_process = cb_video_process;
    cbs.audio_flush = cb_audio_flush;
    cbs.video_flush = cb_video_flush;
    cbs.video_pause = cb_video_pause;
    cbs.video_resume = cb_video_resume;
    cbs.audio_set_client_volume = cb_get_client_volume;
    cbs.audio_set_volume = cb_audio_set_volume;
    cbs.audio_get_format = cb_audio_get_format;
    cbs.report_client_request = cb_report_client;
    cbs.display_pin = cb_display_pin;
    cbs.register_client = cb_register_client;
    cbs.check_register = cb_check_register;
    cbs.passwd = cb_passwd;
    cbs.video_reset = cb_video_reset;
    cbs.video_set_codec_and_size = cb_set_codec_and_size;
    pin_guard_init(pin_enabled, key_known, logf_);

    ntp_global_init(); /* Pflicht: setzt u. a. die QPC-Frequenz (sonst Division durch 0 im Zeit-Thread) */
    raop = raop_init(&cbs);
    if (!raop) { logf_("raop_init fehlgeschlagen"); return 1; }
    raop_set_log_callback(raop, cb_log, NULL);
    raop_set_log_level(raop, log_level);

    char keyfile[1100];
    snprintf(keyfile, sizeof(keyfile), "%s/server.pem", data_dir);
    if (raop_init2(raop, 1, mac, keyfile)) { logf_("raop_init2 fehlgeschlagen"); return 1; }

    size_w = width;
    size_h = height;
    raop_set_plist(raop, "width", width);
    raop_set_plist(raop, "height", height);
    raop_set_plist(raop, "refreshRate", fps);
    raop_set_plist(raop, "maxFPS", fps);
    raop_set_plist(raop, "clientFPSdata", 1); /* Messwerte vom iPhone, siehe log_client_report */
    if (pin_enabled) raop_set_plist(raop, "pin", 10000 + load_or_create_pin()); /* feste PIN */

    unsigned short tcp[3] = { 0, 0, 0 }, udp[3] = { 0, 0, 0 };
    raop_set_tcp_ports(raop, tcp);
    raop_set_udp_ports(raop, udp);
    unsigned short old_port = load_port();
    unsigned short port = old_port;
    int started = raop_start_httpd(raop, &port);
    if (started < 0 && old_port) {
        port = 0; /* Port inzwischen belegt: irgendeinen freien nehmen */
        started = raop_start_httpd(raop, &port);
    }
    if (started < 0) { logf_("Server startet nicht (%d)", started); return 1; }
    if (port != old_port) save_port(port);
    raop_set_port(raop, port);
    raop_set_dnssd(raop, dnssd);

    if (dnssd_register_raop(dnssd, port) || dnssd_register_airplay(dnssd, port)) {
        logf_("Anmelden im Netzwerk (mDNS) fehlgeschlagen");
        return 1;
    }
    logf_("bereit als \"%s\" auf Port %u (%ux%u, %u fps, PIN %s, H.265 %s)", shown, port, width, height, fps,
          pin_enabled ? "an" : "aus", h265_enabled ? "an" : "aus");
    send_msg(MSG_READY, shown, (uint32_t) strlen(shown));

    pthread_t th;
    pthread_create(&th, NULL, stdin_watch, NULL);

    int tick = 0;
    int unplugged = 0; /* Sekunden seit dem Abziehen des USB-Kabels */
    while (!quit) {
        usleep(100 * 1000);
        if (tick % 20 == 0) send_msg(MSG_ALIVE, NULL, 0);
        if (++tick % 10 == 0) {
            mdnsd_hold(open_connections > 0);
            /* zwei PCs mit demselben Namen im Netz: am iPhone wäre nur einer von beiden zu sehen */
            if (open_connections == 0 && name_nr < 9 && mdnsd_conflict()) {
                fit_name(shown, sizeof(shown), name, ++name_nr);
                if (!dnssd_rename(dnssd, shown)) {
                    logf_("ein anderer PC heißt genauso, melde mich als \"%s\"", shown);
                    send_msg(MSG_READY, shown, (uint32_t) strlen(shown));
                }
            }
            /* So lange im Standby, dass das iPhone längst aufgegeben hat: die tote Verbindung gleich beenden,
             * statt noch 15 s auf Rückmeldungen zu warten */
            if (mdnsd_slept() > 15000 && open_connections > 0) {
                logf_("PC war im Standby, alte Verbindung wird beendet");
                reset_httpd = true;
            }
            /* Kabel abgezogen? Dann nicht erst 15 s auf Rückmeldungen warten. Ein Wackler (Netz nach
             * wenigen Sekunden wieder da) darf die Verbindung aber nicht kosten. */
            if (open_connections > 0 && link_usb && mdnsd_peer_usb(client_remote) != 1) {
                if (++unplugged == 2 && !stalled) {
                    stalled = 1;
                    uint8_t v = 1;
                    send_msg(MSG_STALL, &v, 1);
                }
                if (unplugged == 5) {
                    uint8_t v = 2;
                    logf_("USB-Kabel abgezogen oder Hotspot aus, Verbindung wird beendet");
                    link_usb = false;
                    send_msg(MSG_LINK, &v, 1);
                    reset_httpd = true;
                }
            } else {
                unplugged = 0;
            }
            if (open_connections > 0) {
                ++missed_feedback;
                if (missed_feedback == 5 && !stalled) {
                    /* das iPhone meldet sich normalerweise alle 2 s: Verbindung stockt (WLAN kurz weg?) */
                    stalled = 1;
                    uint8_t v = 1;
                    logf_("seit 5 s keine Rückmeldung vom iPhone, warte ...");
                    send_msg(MSG_STALL, &v, 1);
                }
                if (missed_feedback > 15) {
                    logf_("keine Rückmeldung vom iPhone seit 15 s (offene Verbindungen: %d), Verbindung wird zurückgesetzt", open_connections);
                    reset_httpd = true;
                }
            } else {
                missed_feedback = 0;
                stalled = 0;
            }
        }
        if (reset_httpd) {
            reset_httpd = false;
            logf_("Server wird neu gestartet");
            missed_feedback = 0;
            stalled = 0;
            raop_stop_httpd(raop);
            raop_remove_known_connections(raop);
            unsigned short p = raop_get_port(raop);
            int again = raop_start_httpd(raop, &p);
            for (int i = 0; again < 0 && i < 20 && !quit; i++) {
                usleep(100 * 1000); /* Port noch nicht frei */
                again = raop_start_httpd(raop, &p);
            }
            if (again < 0) {
                /* sichtbar, aber nicht erreichbar wäre schlimmer: beenden, die App startet den Dienst neu */
                logf_("Server startet nicht wieder (%d), beende den Dienst", again);
                dnssd_unregister_raop(dnssd);
                dnssd_unregister_airplay(dnssd);
                fflush(stderr);
                _exit(1);
            }
            raop_set_port(raop, p);
            send_msg(MSG_RESET, NULL, 0);
        }
    }

    dnssd_unregister_raop(dnssd);
    dnssd_unregister_airplay(dnssd);
    /* Nicht alles einzeln abbauen: Das wartet bis zu 1 s auf den Server-Thread, und so lange könnte die App den
     * Dienst nicht neu starten. Verbindungen schließt das System beim Beenden sofort. */
    fflush(stderr);
    _exit(0);
}
