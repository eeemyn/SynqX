/*
 * Leitung zum iPhone/iPad.
 *
 * Das Gerät schickt sein Bild über eine TCP-Verbindung. Staut sie sich, lässt es Bilder aus. Auf der Seite des PCs
 * gibt es drei Bremsen, die hier gelöst werden:
 *
 * 1. Empfangsfenster (Windows): Es beginnt klein und wächst erst mit der Zeit. Nach einer Funkpause im WLAN dürfte
 *    das iPhone den Rückstand dann nur in Häppchen nachschicken. Der Dienst bietet von Anfang an 2 MB an.
 *    Linux regelt das selbst besser, ein fester Wert wäre dort kleiner.
 * 2. Verzögerte Bestätigung (Windows): Das letzte Stück eines Bildes wird sonst bis zu 40 ms später bestätigt. Das
 *    Gerät merkt dadurch später, dass etwas verloren ging, und hält die Leitung für langsamer, als sie ist.
 * 3. Vorrang: Windows 11 drosselt Programme ohne sichtbares Fenster, und bei einem Spiel oder Stream auf demselben PC
 *    kommt der Dienst sonst zu spät dran.
 *
 * UxPlay bleibt unverändert, der Linker leitet die Aufrufe hierher um (--wrap, siehe CMakeLists.txt).
 */
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "leitung.h"

#ifdef _WIN32
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>

#define RECEIVE_WINDOW (2 * 1024 * 1024)
/* mstcpip.h, fehlt in älteren MinGW-Fassungen */
#define ACK_FREQUENCY _WSAIOW(IOC_VENDOR, 23)

int __real_netutils_init_socket(unsigned short *port, int use_ipv6, int use_udp);

/* Das Fenster wird beim Verbinden ausgehandelt, muss also schon am wartenden Socket stehen (gilt für alle daraus) */
int __wrap_netutils_init_socket(unsigned short *port, int use_ipv6, int use_udp) {
    int fd = __real_netutils_init_socket(port, use_ipv6, use_udp);
    if (fd != -1 && !use_udp) {
        int size = RECEIVE_WINDOW;
        setsockopt((SOCKET) fd, SOL_SOCKET, SO_RCVBUF, (const char *) &size, sizeof(size));
    }
    return fd;
}

/* accept() kommt aus einer DLL: Umgeleitet wird der Zeiger, über den es aufgerufen wird */
typedef SOCKET(WSAAPI *accept_fn)(SOCKET, struct sockaddr *, int *);
extern accept_fn __real___imp_accept;

static void (*line_log)(const char *fmt, ...) = NULL;

static SOCKET WSAAPI accept_now(SOCKET s, struct sockaddr *addr, int *len) {
    SOCKET c = __real___imp_accept(s, addr, len);
    if (c != INVALID_SOCKET) {
        int err = WSAGetLastError();
        int each = 1; /* jedes Paket sofort bestätigen */
        DWORD got = 0;
        static bool told = false;
        if (WSAIoctl(c, ACK_FREQUENCY, &each, sizeof(each), NULL, 0, &got, NULL, NULL) && !told && line_log) {
            told = true;
            line_log("sofortige Bestätigung geht nicht (Fehler %d)", WSAGetLastError());
        }
        WSASetLastError(err);
    }
    return c;
}
accept_fn __wrap___imp_accept = accept_now;

void line_process_priority(void (*log)(const char *fmt, ...)) {
    line_log = log;
    /* PROCESS_POWER_THROTTLING_STATE: nicht drosseln, Zeitgeber genau lassen (ab Windows 10 1709 bzw. 11) */
    struct { ULONG version, control, state; } off = { 1, 0x1 | 0x4, 0 };
    typedef BOOL(WINAPI *set_fn)(HANDLE, int, LPVOID, DWORD);
    set_fn set = (set_fn) (void *) GetProcAddress(GetModuleHandleA("kernel32.dll"), "SetProcessInformation");
    bool full = set && set(GetCurrentProcess(), 4 /* ProcessPowerThrottling */, &off, sizeof(off));
    if (set && !full) {
        off.control = 0x1; /* Windows 10 kennt den Zeitgeber-Teil nicht */
        full = set(GetCurrentProcess(), 4, &off, sizeof(off));
    }
    bool prio = SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS);
    if (!full || !prio) log("Vorrang nur teilweise möglich (Drosselung aus: %s, Vorrang: %s)", full ? "ja" : "nein", prio ? "ja" : "nein");
}

void line_thread_priority(void) {
    static __thread bool done = false;
    if (done) return;
    done = true;
    SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
}
#else
void line_process_priority(void (*log)(const char *fmt, ...)) { (void) log; }
void line_thread_priority(void) {}
#endif

size_t line_report(const char *xml, char *out, size_t size) {
    size_t n = 0;
    if (!size) return 0;
    const char *p = strstr(xml, "<dict");
    bool key = false;
    while (p && *p) {
        if (*p == '<') {
            /* <key> beginnt einen neuen Wert, <true/> und <false/> sind selbst einer, alles andere ist Verpackung */
            if (!strncmp(p, "<key>", 5)) {
                if (n && n + 2 < size) { out[n++] = ','; out[n++] = ' '; }
                key = true;
            } else if (!strncmp(p, "</key>", 6)) {
                if (n + 1 < size) out[n++] = '=';
                key = false;
            } else if (!strncmp(p, "<true/>", 7) && n + 2 < size) {
                out[n++] = 'j'; out[n++] = 'a';
            } else if (!strncmp(p, "<false/>", 8) && n + 4 < size) {
                memcpy(out + n, "nein", 4);
                n += 4;
            } else if (!strncmp(p, "<data>", 6)) {
                p = strstr(p, "</data>");
                if (!p) break;
            }
            p = strchr(p, '>');
            if (!p) break;
            p++;
            continue;
        }
        unsigned char c = (unsigned char) *p++;
        if (c <= ' ' && !key) {
            /* Einrückung weglassen, aber aufeinanderfolgende Werte einer Liste trennen */
            if (n && out[n - 1] != '=' && out[n - 1] != ' ' && out[n - 1] != ',' && *p != '<' && (unsigned char) *p > ' ' && n + 1 < size) out[n++] = ' ';
            continue;
        }
        if (c < ' ') continue;
        if (n + 1 >= size) break;
        out[n++] = (char) c;
    }
    out[n] = 0;
    return n;
}

unsigned line_width(const char *table, const char *model) {
    size_t n = model ? strlen(model) : 0;
    if (!n || !table) return 0;
    for (const char *p = table; *p;) {
        if (!strncmp(p, model, n) && p[n] == '=') {
            unsigned long w = strtoul(p + n + 1, NULL, 10);
            return w <= 9999 ? (unsigned) w : 0;
        }
        p = strchr(p, ';');
        if (!p) break;
        p++;
    }
    return 0;
}
