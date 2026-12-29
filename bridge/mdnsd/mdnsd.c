/**
 *  SynqX: angepasste Kopie von UxPlay lib/mdnsd/mdnsd.c (LGPL-2.1).
 *  Änderung: IPv4 auf ALLEN Netzwerkkarten (WLAN/LAN und iPhone-Hotspot per USB).
 *  Jede Karte bekommt Antworten mit ihrer eigenen Adresse. Ist ein iPhone per USB
 *  (Persönlicher Hotspot, „Apple Mobile Device Ethernet“) verbunden, hat USB Vorrang:
 *  Im WLAN wird der Dienst abgemeldet, damit dieses iPhone/iPad das Kabel nimmt. Andere
 *  Geräte im WLAN bekommen trotzdem eine Antwort, sobald klar ist, dass sie nicht das
 *  Gerät am Kabel sind (das fragt nämlich gleichzeitig auch über das Kabel).
 *
 *  Copyright (C) 2026  kgbook
 *
 *  This library is free software; you can redistribute it and/or
 *  modify it under the terms of the GNU Lesser General Public
 *  License as published by the Free Software Foundation; either
 *  version 2.1 of the License, or (at your option) any later version.
 *
 *  This library is distributed in the hope that it will be useful,
 *  but WITHOUT ANY WARRANTY; without even the implied warranty of
 *  MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 *  Lesser General Public License for more details.
 */

#include <ctype.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifndef WIN32
#include <ifaddrs.h>
#include <net/if.h>
#include <time.h>
#include <unistd.h>
#endif

#include "../compat.h"
#include "mdnsd.h"

#define MDNS_ADDR4 "224.0.0.251"
#define MDNS_ADDR6 "ff02::fb"
#define MDNS_PORT 5353
#define MDNS_MAX_PACKET 1500
#define MDNS_COMBINED_PACKET_MAX 1200
#define MDNS_TTL_HOST 120

#define DNS_TYPE_A 1
#define DNS_TYPE_AAAA 28
#define DNS_TYPE_PTR 12
#define DNS_TYPE_TXT 16
#define DNS_TYPE_SRV 33
#define DNS_TYPE_ANY 255
#define DNS_CLASS_IN 1
#define DNS_FLAG_RESPONSE 0x8000
#define DNS_FLAG_AUTHORITATIVE 0x0400
#define DNS_CACHE_FLUSH 0x8000
#define DNS_UNICAST_RESPONSE 0x8000

typedef struct {
    unsigned char bytes[MDNS_MAX_PACKET];
    size_t length;
} mdns_packet_t;

typedef enum {
    MDNS_FAMILY_IPV4,
    MDNS_FAMILY_IPV6
} mdns_family_t;

#define MDNS_MAX_IFACES 16
#ifdef _WIN32
#define MDNS_REFRESH_MS 1000    /* so oft werden die Netzwerkkarten neu eingelesen (Änderungen meldet Windows sofort) */
#else
#define MDNS_REFRESH_MS 250     /* hier meldet sie niemand, das Einlesen ist dafür billig */
#endif
#define MDNS_TICK_MS 100        /* so lange wartet der Dienst höchstens auf ein Paket, dann schaut er nach dem Rest */
#define MDNS_WAKE_MS 5000       /* so lange nicht gelaufen: Der PC war im Standby */
#define MDNS_ASK_WAIT_MS 700    /* so lange warten, ob dieselbe Frage auch über das Kabel kommt */
#define MDNS_USB_ASKED_MS 5000  /* Frage übers Kabel so lange her: das WLAN-Gerät ist ein anderes */
#define MDNS_SERVED_MS 60000    /* direkt beantwortete Geräte so lange nicht zusätzlich per Multicast beantworten */
#define MDNS_TTL_PAUSED 120     /* Antwort im pausierten WLAN nur kurz merken lassen */
#define MDNS_MAX_SERVED 8

typedef struct {
    uint32_t addr;   /* Netzwerk-Byte-Reihenfolge */
    uint32_t mask;   /* Netzwerk-Byte-Reihenfolge */
    int usb;         /* iPhone per USB (Persönlicher Hotspot) */
    unsigned int index; /* Nummer der Karte: nach Aus- und Einstecken evtl. neu, auch bei gleicher Adresse */
    int bye;         /* im WLAN noch abzumelden (USB hat übernommen) */
    char desc[64];
} mdns_iface_t;

/* Frage aus dem pausierten WLAN, die noch auf ihre Antwort wartet */
typedef struct {
    int used;
    uint64_t due;
    struct sockaddr_in from;
    int airplay, raop, host;
    int direct;      /* direkte Antwort (Unicast) erwünscht */
} mdns_ask_t;

struct mdnsd_s {
    char host_name[MDNSD_MAX_NAME];
    mdnsd_service_t airplay;
    mdnsd_service_t raop;

    uint32_t ipv4_addr;
    mdns_iface_t ifaces[MDNS_MAX_IFACES];
    int n_ifaces;
    uint64_t next_refresh;
    uint64_t next_announce;   /* Ankündigung wiederholen (0 = nicht nötig) */
    int announces_left;
    unsigned int announce_gap; /* Abstand zur nächsten Wiederholung, verdoppelt sich */
    uint64_t last_run;        /* letzter Durchlauf, um einen Standby zu erkennen */
    uint64_t woke_at;         /* aufgewacht um (0 = nichts mehr zu tun) */
    int wake_step;            /* so oft seitdem schon neu angemeldet */
    uint64_t slept;           /* Dauer des letzten Standbys in ms, für mdnsd_slept() */
#ifdef _WIN32
    HANDLE net_watch;         /* Meldung von Windows, wenn sich eine Adresse ändert */
    HANDLE power_watch;       /* Meldung von Windows beim Einschlafen und Aufwachen */
#endif
    uint64_t usb_asked;       /* letzte AirPlay-Frage über das USB-Kabel (0 = noch keine) */
    int conflict;             /* ein anderer PC im Netz heißt genauso, dieser hier soll ausweichen */
    int hold;                 /* es wird gerade gespiegelt: im WLAN noch nicht abmelden */
    mdns_ask_t asks[MDNS_MAX_SERVED];
    struct { uint32_t addr; uint64_t at; } served[MDNS_MAX_SERVED];
    unsigned char ipv6_addr[16];
    unsigned int ipv6_scope_id;
    int sock_fd4;
    int sock_fd6;
    int running;
    thread_handle_t thread;
    mutex_handle_t mutex;
};

/* der eine Dienst dieses Programms, für mdnsd_peer_usb() und mdnsd_hold() */
static mdnsd_t *the_mdnsd = NULL;

#ifdef _WIN32
/* von Windows gemeldet: Eine Netzwerkkarte hat eine Adresse bekommen oder verloren */
static volatile LONG mdns_net_changed = 0;

static VOID NETIOAPI_API_ mdns_on_net_change(PVOID ctx, PMIB_UNICASTIPADDRESS_ROW row, MIB_NOTIFICATION_TYPE type)
{
    (void) ctx;
    (void) row;
    (void) type;
    InterlockedExchange(&mdns_net_changed, 1);
}

/* von Windows gemeldet: Der PC ist aufgewacht. Erkennt auch einen kurzen Standby, den die Uhr nicht verrät. */
static volatile LONG mdns_resumed = 0;

static ULONG CALLBACK mdns_on_power(PVOID ctx, ULONG type, PVOID setting)
{
    (void) ctx;
    (void) setting;
    if (type == PBT_APMRESUMEAUTOMATIC) {
        InterlockedExchange(&mdns_resumed, 1);
    }
    return ERROR_SUCCESS;
}

/* Zur Laufzeit gesucht, damit keine weitere Bibliothek nötig ist. Fehlt die Funktion, bleibt die Uhr. */
static HANDLE mdns_watch_power(void)
{
    typedef DWORD (WINAPI *register_fn)(DWORD, HANDLE, HANDLE *);
    static struct {
        ULONG (CALLBACK *callback)(PVOID, ULONG, PVOID);
        PVOID context;
    } params = { mdns_on_power, NULL };
    HMODULE lib = LoadLibraryExA("powrprof.dll", NULL, LOAD_LIBRARY_SEARCH_SYSTEM32);
    register_fn reg = lib ? (register_fn) (void *) GetProcAddress(lib, "PowerRegisterSuspendResumeNotification") : NULL;
    HANDLE watch = NULL;

    if (!reg || reg(2 /* DEVICE_NOTIFY_CALLBACK */, (HANDLE) &params, &watch) != ERROR_SUCCESS) {
        return NULL;
    }
    return watch; /* gilt bis zum Ende des Programms */
}
#endif

/* Nach dem Aufwachen (sofort und so viele ms danach) neu anmelden. Bis das Netzwerk wieder ganz da ist, vergehen
 * je nach PC und Router einige Sekunden, und was vorher gesendet wird, geht verloren. */
static const unsigned int mdns_wake_steps[] = { 0, 1000, 3000, 6000, 10000, 15000, 20000, 30000, 45000, 60000 };
#define MDNS_WAKE_STEPS ((int) (sizeof(mdns_wake_steps) / sizeof(mdns_wake_steps[0])))

/* Uhr, die im Standby weiterläuft */
static uint64_t mdns_now_ms(void)
{
#ifdef _WIN32
    return GetTickCount64();
#else
    struct timespec ts;
#ifdef CLOCK_BOOTTIME
    if (clock_gettime(CLOCK_BOOTTIME, &ts))
#endif
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t) ts.tv_sec * 1000u + (uint64_t) ts.tv_nsec / 1000000u;
#endif
}

static void mdns_pause_ms(unsigned int ms)
{
#ifdef _WIN32
    Sleep(ms);
#else
    usleep(ms * 1000);
#endif
}

/* 172.20.10.0/28: dieses Netz vergibt der Persönliche Hotspot von iPhone und iPad immer */
static int mdns_is_hotspot(uint32_t addr)
{
    return (ntohl(addr) & 0xfffffff0u) == 0xac140a00u;
}

/* 192.168.237.1: Adresse des PCs am Kabel ohne Hotspot, vergeben von synqx-kabel (crates/kabel) */
static int mdns_is_kabel(uint32_t addr)
{
    return ntohl(addr) == 0xc0a8ed01u;
}

static int mdns_put_u8(mdns_packet_t *packet, unsigned int value)
{
    if (packet->length + 1 > sizeof(packet->bytes)) {
        return -1;
    }
    packet->bytes[packet->length++] = (unsigned char) value;
    return 0;
}

static int mdns_put_u16(mdns_packet_t *packet, unsigned int value)
{
    if (packet->length + 2 > sizeof(packet->bytes)) {
        return -1;
    }
    packet->bytes[packet->length++] = (unsigned char) ((value >> 8) & 0xff);
    packet->bytes[packet->length++] = (unsigned char) (value & 0xff);
    return 0;
}

static int mdns_put_u32(mdns_packet_t *packet, uint32_t value)
{
    if (packet->length + 4 > sizeof(packet->bytes)) {
        return -1;
    }
    packet->bytes[packet->length++] = (unsigned char) ((value >> 24) & 0xff);
    packet->bytes[packet->length++] = (unsigned char) ((value >> 16) & 0xff);
    packet->bytes[packet->length++] = (unsigned char) ((value >> 8) & 0xff);
    packet->bytes[packet->length++] = (unsigned char) (value & 0xff);
    return 0;
}

static int mdns_put_bytes(mdns_packet_t *packet, const void *bytes, size_t length)
{
    if (packet->length + length > sizeof(packet->bytes)) {
        return -1;
    }
    memcpy(packet->bytes + packet->length, bytes, length);
    packet->length += length;
    return 0;
}

static int mdns_put_name(mdns_packet_t *packet, const char *name)
{
    const char *label = name;

    while (label && *label) {
        const char *dot = strchr(label, '.');
        size_t length = dot ? (size_t) (dot - label) : strlen(label);

        if (length > 63 || mdns_put_u8(packet, (unsigned int) length)) {
            return -1;
        }
        for (size_t i = 0; i < length; i++) {
            if (mdns_put_u8(packet, label[i] == MDNSD_DOT ? '.' : (unsigned char) label[i])) {
                return -1;
            }
        }
        if (!dot) {
            break;
        }
        label = dot + 1;
    }

    return mdns_put_u8(packet, 0);
}

static int mdns_begin_rr(mdns_packet_t *packet, const char *name, unsigned int type,
                         unsigned int cls, uint32_t ttl, size_t *rdlength_pos)
{
    if (mdns_put_name(packet, name) ||
        mdns_put_u16(packet, type) ||
        mdns_put_u16(packet, cls) ||
        mdns_put_u32(packet, ttl)) {
        return -1;
    }
    *rdlength_pos = packet->length;
    return mdns_put_u16(packet, 0);
}

static void mdns_end_rr(mdns_packet_t *packet, size_t rdlength_pos)
{
    size_t rdlength = packet->length - rdlength_pos - 2;
    packet->bytes[rdlength_pos] = (unsigned char) ((rdlength >> 8) & 0xff);
    packet->bytes[rdlength_pos + 1] = (unsigned char) (rdlength & 0xff);
}

static int mdns_add_ptr(mdns_packet_t *packet, const char *name, const char *ptr,
                        uint32_t ttl)
{
    size_t rdlength_pos;
    if (mdns_begin_rr(packet, name, DNS_TYPE_PTR, DNS_CLASS_IN, ttl, &rdlength_pos) ||
        mdns_put_name(packet, ptr)) {
        return -1;
    }
    mdns_end_rr(packet, rdlength_pos);
    return 0;
}

static int mdns_add_srv(mdns_packet_t *packet, const char *name, unsigned short port,
                        const char *target, uint32_t ttl)
{
    size_t rdlength_pos;
    if (mdns_begin_rr(packet, name, DNS_TYPE_SRV, DNS_CLASS_IN | DNS_CACHE_FLUSH,
                      ttl, &rdlength_pos) ||
        mdns_put_u16(packet, 0) ||
        mdns_put_u16(packet, 0) ||
        mdns_put_u16(packet, port) ||
        mdns_put_name(packet, target)) {
        return -1;
    }
    mdns_end_rr(packet, rdlength_pos);
    return 0;
}

static int mdns_add_txt(mdns_packet_t *packet, const char *name, const mdnsd_txt_t *txt,
                        uint32_t ttl)
{
    size_t rdlength_pos;
    if (mdns_begin_rr(packet, name, DNS_TYPE_TXT, DNS_CLASS_IN | DNS_CACHE_FLUSH,
                      ttl, &rdlength_pos) ||
        mdns_put_bytes(packet, txt->bytes, (size_t) txt->length)) {
        return -1;
    }
    mdns_end_rr(packet, rdlength_pos);
    return 0;
}

static int mdns_add_a(mdns_packet_t *packet, const char *name, uint32_t addr,
                      uint32_t ttl)
{
    size_t rdlength_pos;
    if (!addr) {
        return 0;
    }
    if (mdns_begin_rr(packet, name, DNS_TYPE_A, DNS_CLASS_IN | DNS_CACHE_FLUSH,
                      ttl, &rdlength_pos) ||
        mdns_put_bytes(packet, &addr, sizeof(addr))) {
        return -1;
    }
    mdns_end_rr(packet, rdlength_pos);
    return 0;
}

static int mdns_has_ipv6_addr(const unsigned char addr[16])
{
    static const unsigned char zero[16] = {0};
    return memcmp(addr, zero, sizeof(zero)) != 0;
}

static int mdns_add_aaaa(mdns_packet_t *packet, const char *name,
                         const unsigned char addr[16], uint32_t ttl)
{
    size_t rdlength_pos;

    if (!mdns_has_ipv6_addr(addr)) {
        return 0;
    }
    if (mdns_begin_rr(packet, name, DNS_TYPE_AAAA,
                      DNS_CLASS_IN | DNS_CACHE_FLUSH, ttl, &rdlength_pos) ||
        mdns_put_bytes(packet, addr, 16)) {
        return -1;
    }
    mdns_end_rr(packet, rdlength_pos);
    return 0;
}

static int mdns_add_host_records(mdnsd_t *mdnsd, mdns_packet_t *packet,
                                 uint32_t ttl, unsigned int *answers,
                                 mdns_family_t family)
{
    /*
     * Treat the IPv4 and IPv6 sockets as logical mDNS interfaces. This keeps
     * AirPlay clients from seeing cross-family host records in one response
     * and opening two TCP connections for the same service.
     */
    if (family == MDNS_FAMILY_IPV4) {
        if (mdns_add_a(packet, mdnsd->host_name, mdnsd->ipv4_addr, ttl)) {
            return -1;
        }
        if (mdnsd->ipv4_addr) {
            (*answers)++;
        }
    } else {
        if (mdns_add_aaaa(packet, mdnsd->host_name, mdnsd->ipv6_addr, ttl)) {
            return -1;
        }
        if (mdns_has_ipv6_addr(mdnsd->ipv6_addr)) {
            (*answers)++;
        }
    }

    return 0;
}

static uint16_t mdns_read_u16(const unsigned char *bytes)
{
    return (uint16_t) (((uint16_t) bytes[0] << 8) | bytes[1]);
}

static int mdns_read_name(const unsigned char *packet, size_t packet_len,
                          size_t *offset, char *name, size_t name_len)
{
    size_t pos = *offset;
    size_t out = 0;
    int jumped = 0;
    int jumps = 0;

    while (pos < packet_len) {
        unsigned int length = packet[pos++];

        if (length == 0) {
            if (!jumped) {
                *offset = pos;
            }
            if (out == 0) {
                if (name_len < 2) {
                    return -1;
                }
                name[out++] = '.';
            }
            name[out] = '\0';
            return 0;
        }

        if ((length & 0xc0) == 0xc0) {
            unsigned int ptr;
            if (pos >= packet_len || ++jumps > 16) {
                return -1;
            }
            ptr = ((length & 0x3f) << 8) | packet[pos++];
            if (ptr >= packet_len) {
                return -1;
            }
            if (!jumped) {
                *offset = pos;
            }
            pos = ptr;
            jumped = 1;
            continue;
        }

        if ((length & 0xc0) || pos + length > packet_len) {
            return -1;
        }
        if (out) {
            if (out + 1 >= name_len) {
                return -1;
            }
            name[out++] = '.';
        }
        if (out + length >= name_len) {
            return -1;
        }
        for (unsigned int i = 0; i < length; i++) {
            name[out++] = packet[pos + i] == '.' ? MDNSD_DOT : (char) packet[pos + i];
        }
        pos += length;
    }

    return -1;
}

static int mdns_name_equals(const char *left, const char *right)
{
    while (*left && *right) {
        if (tolower((unsigned char) *left) != tolower((unsigned char) *right)) {
            return 0;
        }
        left++;
        right++;
    }
    return *left == '\0' && *right == '\0';
}

static int mdns_query_type_matches(uint16_t query_type, uint16_t record_type)
{
    return query_type == record_type || query_type == DNS_TYPE_ANY;
}

#ifdef _WIN32
static int mdns_is_virtual(const wchar_t *desc)
{
    return wcsstr(desc, L"Hyper-V") || wcsstr(desc, L"Virtual") || wcsstr(desc, L"WSL") || wcsstr(desc, L"vEthernet");
}
#endif

static uint32_t mdns_get_default_ipv4(void)
{
    uint32_t addr = 0;
#ifdef _WIN32
    ULONG buflen = 15000;
    PIP_ADAPTER_ADDRESSES pAddresses = NULL;
    DWORD dwRetVal = 0;

    pAddresses = (IP_ADAPTER_ADDRESSES *) malloc(buflen);
    if (!pAddresses) {
        return 0;
    }
    dwRetVal = GetAdaptersAddresses(AF_INET, GAA_FLAG_INCLUDE_GATEWAYS, NULL, pAddresses, &buflen);
    if (dwRetVal == ERROR_BUFFER_OVERFLOW) {
        free(pAddresses);
        pAddresses = (IP_ADAPTER_ADDRESSES *) malloc(buflen); 
        if (!pAddresses) {
            return 0;
        }
        dwRetVal = GetAdaptersAddresses(AF_INET, GAA_FLAG_INCLUDE_GATEWAYS, NULL, pAddresses, &buflen);
    }
    
    if (dwRetVal == NO_ERROR) {
        /* echte Karten zuerst, virtuelle nur, wenn es keine andere gibt (siehe mdns_scan_ipv4) */
        for (int pass = 0; pass < 2 && !addr; pass++)
        for (PIP_ADAPTER_ADDRESSES pCurr = pAddresses; pCurr; pCurr = pCurr->Next) {
            if (pCurr->OperStatus == IfOperStatusUp && 
                pCurr->IfType != IF_TYPE_SOFTWARE_LOOPBACK &&
                pCurr->FirstGatewayAddress != NULL && 
                mdns_is_virtual(pCurr->Description) == pass) {
                
                if (pCurr->FirstUnicastAddress != NULL) {
                    struct sockaddr_in *sockaddr_ipv4 = (struct sockaddr_in *)pCurr->FirstUnicastAddress->Address.lpSockaddr;
                    addr = sockaddr_ipv4->sin_addr.s_addr;
                    break; 
                }
            }
        }
    }
    free(pAddresses);
#else    
    int fd;
    struct sockaddr_in remote;
    struct sockaddr_in local;
    socklen_t local_len = sizeof(local);

    fd = socket(AF_INET, SOCK_DGRAM, 0);
    if (fd == -1) {
        return 0;
    }

    memset(&remote, 0, sizeof(remote));
    remote.sin_family = AF_INET;
    remote.sin_port = htons(MDNS_PORT);
    inet_pton(AF_INET, MDNS_ADDR4, &remote.sin_addr);

    if (connect(fd, (struct sockaddr *) &remote, sizeof(remote)) == 0 &&
        getsockname(fd, (struct sockaddr *) &local, &local_len) == 0) {
        addr = local.sin_addr.s_addr;
    }

    CLOSESOCKET(fd);
#endif
    //printf("local ipv4 address %d.%d.%d.%d\n",  (addr & 0xff), ((addr >> 8) & 0xff),
    //       ((addr >> 16) & 0xff),((addr >> 24) & 0xff));
    
    return addr;
}

#ifndef _WIN32
/* iPhone/iPad per USB? Am Treiber „ipheth“ erkannt, sonst am Hotspot-Netz auf einer echten
 * Karte, die weder WLAN noch Bluetooth ist (gleiche Regel wie crates/desktop/src/sys.rs). */
static int mdns_linux_usb(const char *name, uint32_t addr)
{
    char path[128];
    char target[256];
    ssize_t len;

    snprintf(path, sizeof(path), "/sys/class/net/%s/device/driver", name);
    len = readlink(path, target, sizeof(target) - 1);
    if (len > 0) {
        const char *driver;
        target[len] = '\0';
        driver = strrchr(target, '/');
        if (!strcmp(driver ? driver + 1 : target, "ipheth")) {
            return 1;
        }
    }
    if (!mdns_is_hotspot(addr) || !strncmp(name, "bnep", 4)) {
        return 0;
    }
    snprintf(path, sizeof(path), "/sys/class/net/%s/wireless", name);
    if (access(path, F_OK) == 0) {
        return 0;
    }
    snprintf(path, sizeof(path), "/sys/class/net/%s/device", name);
    return access(path, F_OK) == 0;
}
#endif

/* Alle aktiven IPv4-Netzwerkkarten (virtuelle nur, wenn es keine echte mit Router gibt) */
static int mdns_scan_ipv4(mdns_iface_t *out, int max)
{
    int n = 0;
#ifdef _WIN32
    ULONG buflen = 15000;
    PIP_ADAPTER_ADDRESSES list = NULL;
    DWORD ret = ERROR_BUFFER_OVERFLOW;
    for (int tries = 0; tries < 3 && ret == ERROR_BUFFER_OVERFLOW; tries++) {
        free(list);
        list = (IP_ADAPTER_ADDRESSES *) malloc(buflen);
        if (!list) {
            return 0;
        }
        ret = GetAdaptersAddresses(AF_INET, GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_INCLUDE_GATEWAYS,
                                   NULL, list, &buflen);
    }
    /* Virtuelle Karten mit Router nur, wenn keine echte einen hat: Mit einem externen Hyper-V-Switch liegt die
     * Adresse des PCs auf „vEthernet“ statt auf der echten Karte, und in einer virtuellen Maschine gibt es nur sie. */
    int real = 0;
    if (ret == NO_ERROR) {
        for (PIP_ADAPTER_ADDRESSES a = list; a; a = a->Next) {
            real |= a->OperStatus == IfOperStatusUp && a->IfType != IF_TYPE_SOFTWARE_LOOPBACK &&
                    a->FirstGatewayAddress != NULL && !mdns_is_virtual(a->Description);
        }
        for (PIP_ADAPTER_ADDRESSES a = list; a && n < max; a = a->Next) {
            if (a->OperStatus != IfOperStatusUp || a->IfType == IF_TYPE_SOFTWARE_LOOPBACK) {
                continue;
            }
            int apple = wcsstr(a->Description, L"Apple Mobile Device") != NULL;
            int cable = a->IfType == IF_TYPE_ETHERNET_CSMACD && !wcsstr(a->Description, L"Bluetooth");
            int virt = mdns_is_virtual(a->Description);
            int skip = (virt && real) || a->FirstGatewayAddress == NULL;
            for (PIP_ADAPTER_UNICAST_ADDRESS u = a->FirstUnicastAddress; u && n < max; u = u->Next) {
                struct sockaddr_in *sin = (struct sockaddr_in *) u->Address.lpSockaddr;
                uint32_t host = ntohl(sin->sin_addr.s_addr);
                if (sin->sin_family != AF_INET || (host >> 16) == 0xa9fe) { /* 169.254.x.x */
                    continue;
                }
                if (u->DadState != IpDadStatePreferred && u->DadState != IpDadStateDeprecated) {
                    /* Windows prüft die neue Adresse noch, Senden ginge ins Leere. Sobald sie gilt, meldet es sich. */
                    continue;
                }
                /* USB: Apples Treiber, sonst (anderer Treiber, z. B. NCM) am Hotspot-Netz erkannt */
                int usb = apple || (cable && !virt && !skip && mdns_is_hotspot(sin->sin_addr.s_addr)) ||
                          /* ohne Hotspot: hat absichtlich kein Gateway */
                          (cable && !virt && mdns_is_kabel(sin->sin_addr.s_addr));
                if (skip && !usb) {
                    continue;
                }
                unsigned int len = u->OnLinkPrefixLength;
                out[n].addr = sin->sin_addr.s_addr;
                out[n].mask = htonl(len == 0 || len > 32 ? 0xffffff00u : (uint32_t) (0xffffffffull << (32 - len)));
                out[n].usb = usb;
                out[n].index = a->IfIndex;
                out[n].bye = 0;
                snprintf(out[n].desc, sizeof(out[n].desc), "%ls", a->Description);
                n++;
            }
        }
    }
    free(list);
#else
    struct ifaddrs *ifaddr = NULL;
    if (getifaddrs(&ifaddr) == -1) {
        return 0;
    }
    for (struct ifaddrs *ifa = ifaddr; ifa && n < max; ifa = ifa->ifa_next) {
        if (!ifa->ifa_addr || ifa->ifa_addr->sa_family != AF_INET || !(ifa->ifa_flags & IFF_UP) ||
            (ifa->ifa_flags & IFF_LOOPBACK) || !(ifa->ifa_flags & IFF_MULTICAST)) {
            continue;
        }
        out[n].addr = ((struct sockaddr_in *) ifa->ifa_addr)->sin_addr.s_addr;
        out[n].mask = ifa->ifa_netmask ? ((struct sockaddr_in *) ifa->ifa_netmask)->sin_addr.s_addr : htonl(0xffffff00u);
        out[n].usb = mdns_linux_usb(ifa->ifa_name, out[n].addr);
        out[n].index = if_nametoindex(ifa->ifa_name);
        out[n].bye = 0;
        snprintf(out[n].desc, sizeof(out[n].desc), "%s", ifa->ifa_name);
        n++;
    }
    freeifaddrs(ifaddr);
#endif
    return n;
}

static int mdns_has_usb(const mdnsd_t *mdnsd)
{
    for (int i = 0; i < mdnsd->n_ifaces; i++) {
        if (mdnsd->ifaces[i].usb) {
            return 1;
        }
    }
    return 0;
}

/* Auf dieser Karte von selbst ankündigen und sofort antworten? (USB vorhanden → nur USB) */
static int mdns_iface_active(const mdnsd_t *mdnsd, int i)
{
    return !mdns_has_usb(mdnsd) || mdnsd->ifaces[i].usb;
}

/* IPv6 (nur Linux) läuft auf einer festen Karte: pausieren, wenn USB Vorrang hat und sie nicht das Kabel ist */
static int mdns_ipv6_active(const mdnsd_t *mdnsd)
{
    for (int i = 0; i < mdnsd->n_ifaces; i++) {
        if (mdnsd->ifaces[i].usb && mdnsd->ifaces[i].index == mdnsd->ipv6_scope_id) {
            return 1;
        }
    }
    return !mdns_has_usb(mdnsd);
}

static int mdns_get_default_ipv6(unsigned char addr[16], unsigned int *scope_id)
{
#ifdef WIN32
    (void) addr;
    (void) scope_id;
    return 0;
#else
    struct ifaddrs *ifaddr = NULL;
    struct ifaddrs *ifa;
    int found = 0;

    memset(addr, 0, 16);
    *scope_id = 0;

    if (getifaddrs(&ifaddr) == -1) {
        return 0;
    }

    for (ifa = ifaddr; ifa; ifa = ifa->ifa_next) {
        struct sockaddr_in6 *sin6;
        unsigned char *bytes;

        if (!ifa->ifa_addr || ifa->ifa_addr->sa_family != AF_INET6 ||
            !(ifa->ifa_flags & IFF_UP) ||
            !(ifa->ifa_flags & IFF_MULTICAST) ||
            (ifa->ifa_flags & IFF_LOOPBACK)) {
            continue;
        }

        sin6 = (struct sockaddr_in6 *) ifa->ifa_addr;
        bytes = sin6->sin6_addr.s6_addr;
        if (IN6_IS_ADDR_UNSPECIFIED(&sin6->sin6_addr) ||
            IN6_IS_ADDR_LOOPBACK(&sin6->sin6_addr)) {
            continue;
        }

        if (!found || IN6_IS_ADDR_LINKLOCAL(&sin6->sin6_addr)) {
            memcpy(addr, bytes, 16);
            *scope_id = sin6->sin6_scope_id;
            if (!*scope_id) {
                *scope_id = if_nametoindex(ifa->ifa_name);
            }
            found = 1;
            if (IN6_IS_ADDR_LINKLOCAL(&sin6->sin6_addr)) {
                break;
            }
        }
    }

    freeifaddrs(ifaddr);
    if (!*scope_id) {
        memset(addr, 0, 16);
        return 0;
    }
    return found;
#endif
}

static int mdns_open_socket4(uint32_t iface_addr)
{
    int fd;
    int one = 1;
    unsigned char ttl = 255;
    unsigned char loop = 1;
    struct sockaddr_in addr;
    struct ip_mreq mreq;

    fd = socket(AF_INET, SOCK_DGRAM, 0);
    if (fd == -1) {
        return -SOCKET_GET_ERROR();
    }

    setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, (const char *) &one, sizeof(one));
#ifdef SO_REUSEPORT
    setsockopt(fd, SOL_SOCKET, SO_REUSEPORT, (const char *) &one, sizeof(one));
#endif
    setsockopt(fd, IPPROTO_IP, IP_MULTICAST_TTL, (const char *) &ttl, sizeof(ttl));
    setsockopt(fd, IPPROTO_IP, IP_MULTICAST_LOOP, (const char *) &loop, sizeof(loop));

    if (iface_addr) {
        struct in_addr iface;
        iface.s_addr = iface_addr;
        setsockopt(fd, IPPROTO_IP, IP_MULTICAST_IF, (const char *) &iface, sizeof(iface));
    }

    memset(&addr, 0, sizeof(addr));
    addr.sin_family = AF_INET;
    addr.sin_port = htons(MDNS_PORT);
    addr.sin_addr.s_addr = htonl(INADDR_ANY);

    if (bind(fd, (struct sockaddr *) &addr, sizeof(addr)) == -1) {
        int error = SOCKET_GET_ERROR();
        CLOSESOCKET(fd);
        return -error;
    }

    if (!iface_addr) {
        /* Der Gruppe tritt mdns_refresh_ifaces_locked() auf jeder Karte einzeln bei. Hier beizutreten schlägt
         * ohne Netzwerk fehl, und der Dienst würde nicht starten, solange nur noch das USB-Kabel fehlt. */
        return fd;
    }

    memset(&mreq, 0, sizeof(mreq));
    inet_pton(AF_INET, MDNS_ADDR4, &mreq.imr_multiaddr);
    mreq.imr_interface.s_addr = iface_addr;
    if (setsockopt(fd, IPPROTO_IP, IP_ADD_MEMBERSHIP,
                   (const char *) &mreq, sizeof(mreq)) == -1) {
        int error = SOCKET_GET_ERROR();
        if (iface_addr) {
            mreq.imr_interface.s_addr = htonl(INADDR_ANY);
            if (setsockopt(fd, IPPROTO_IP, IP_ADD_MEMBERSHIP,
                           (const char *) &mreq, sizeof(mreq)) == 0) {
                return fd;
            }
        }
        CLOSESOCKET(fd);
        return -error;
    }

    return fd;
}

static int mdns_open_socket6(unsigned int scope_id)
{
    int fd;
    int one = 1;
    int hops = 255;
    unsigned int loop = 1;
    struct sockaddr_in6 addr;
    struct ipv6_mreq mreq;

    if (!scope_id) {
        return -1;
    }

    fd = socket(AF_INET6, SOCK_DGRAM, 0);
    if (fd == -1) {
        return -SOCKET_GET_ERROR();
    }

    setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, (const char *) &one, sizeof(one));
#ifdef SO_REUSEPORT
    setsockopt(fd, SOL_SOCKET, SO_REUSEPORT, (const char *) &one, sizeof(one));
#endif
    setsockopt(fd, IPPROTO_IPV6, IPV6_V6ONLY, (const char *) &one, sizeof(one));
    setsockopt(fd, IPPROTO_IPV6, IPV6_MULTICAST_HOPS, (const char *) &hops, sizeof(hops));
    setsockopt(fd, IPPROTO_IPV6, IPV6_MULTICAST_LOOP, (const char *) &loop, sizeof(loop));
    setsockopt(fd, IPPROTO_IPV6, IPV6_MULTICAST_IF, (const char *) &scope_id, sizeof(scope_id));

    memset(&addr, 0, sizeof(addr));
    addr.sin6_family = AF_INET6;
    addr.sin6_port = htons(MDNS_PORT);
    addr.sin6_addr = in6addr_any;

    if (bind(fd, (struct sockaddr *) &addr, sizeof(addr)) == -1) {
        int error = SOCKET_GET_ERROR();
        CLOSESOCKET(fd);
        return -error;
    }

    memset(&mreq, 0, sizeof(mreq));
    inet_pton(AF_INET6, MDNS_ADDR6, &mreq.ipv6mr_multiaddr);
    mreq.ipv6mr_interface = scope_id;
    if (setsockopt(fd, IPPROTO_IPV6, IPV6_JOIN_GROUP,
                   (const char *) &mreq, sizeof(mreq)) == -1) {
        int error = SOCKET_GET_ERROR();
        CLOSESOCKET(fd);
        return -error;
    }

    return fd;
}

static int mdns_begin_response(mdns_packet_t *packet, size_t *count_pos)
{
    memset(packet, 0, sizeof(*packet));
    if (mdns_put_u16(packet, 0) ||
        mdns_put_u16(packet, DNS_FLAG_RESPONSE | DNS_FLAG_AUTHORITATIVE) ||
        mdns_put_u16(packet, 0)) {
        return -1;
    }
    *count_pos = packet->length;
    return mdns_put_u16(packet, 0) ||
           mdns_put_u16(packet, 0) ||
           mdns_put_u16(packet, 0);
}

static void mdns_finish_response(mdns_packet_t *packet, size_t count_pos,
                                 unsigned int answers)
{
    packet->bytes[count_pos] = (unsigned char) ((answers >> 8) & 0xff);
    packet->bytes[count_pos + 1] = (unsigned char) (answers & 0xff);
}

static int mdns_add_service_records(mdns_packet_t *packet,
                                    const mdnsd_service_t *service,
                                    const char *host_name, uint32_t ttl)
{
    if (!service->registered) {
        return 0;
    }

    return mdns_add_ptr(packet, "_services._dns-sd._udp.local", service->type, ttl) ||
           mdns_add_ptr(packet, service->type, service->name, ttl) ||
           mdns_add_srv(packet, service->name, service->port, host_name,
                        ttl ? MDNS_TTL_HOST : 0) ||
           mdns_add_txt(packet, service->name, &service->txt, ttl);
}

static int mdns_build_response(mdnsd_t *mdnsd, mdns_packet_t *packet,
                               const mdnsd_service_t *service,
                               int include_host, uint32_t ttl,
                               mdns_family_t family)
{
    size_t count_pos;
    unsigned int answers = 0;
    size_t before;

    if (mdns_begin_response(packet, &count_pos)) {
        return -1;
    }

    if (service && service->registered) {
        before = packet->length;
        if (mdns_add_service_records(packet, service, mdnsd->host_name, ttl)) {
            return -1;
        }
        if (packet->length != before) {
            answers += 4;
        }
    }

    if (include_host &&
        mdns_add_host_records(mdnsd, packet, ttl ? MDNS_TTL_HOST : 0,
                              &answers, family)) {
        return -1;
    }

    mdns_finish_response(packet, count_pos, answers);
    return answers ? 0 : -1;
}

static int mdns_build_combined_response(mdnsd_t *mdnsd, mdns_packet_t *packet,
                                        int include_airplay, int include_raop,
                                        int include_host, uint32_t ttl,
                                        mdns_family_t family)
{
    size_t count_pos;
    unsigned int answers = 0;
    size_t before;

    if (mdns_begin_response(packet, &count_pos)) {
        return -1;
    }

    if (include_airplay && mdnsd->airplay.registered) {
        before = packet->length;
        if (mdns_add_service_records(packet, &mdnsd->airplay, mdnsd->host_name,
                                     ttl)) {
            return -1;
        }
        if (packet->length != before) {
            answers += 4;
        }
    }

    if (include_raop && mdnsd->raop.registered) {
        before = packet->length;
        if (mdns_add_service_records(packet, &mdnsd->raop, mdnsd->host_name,
                                     ttl)) {
            return -1;
        }
        if (packet->length != before) {
            answers += 4;
        }
    }

    if (include_host &&
        mdns_add_host_records(mdnsd, packet, ttl ? MDNS_TTL_HOST : 0,
                              &answers, family)) {
        return -1;
    }

    if (!answers || packet->length > MDNS_COMBINED_PACKET_MAX) {
        return -1;
    }

    mdns_finish_response(packet, count_pos, answers);
    return 0;
}

static void mdns_send_packet4(mdnsd_t *mdnsd, const mdns_packet_t *packet,
                              const struct sockaddr_in *to)
{
    struct sockaddr_in addr;

    if (mdnsd->sock_fd4 == -1 || !packet->length) {
        return;
    }

    if (to) {
        addr = *to;
    } else {
        memset(&addr, 0, sizeof(addr));
        addr.sin_family = AF_INET;
        addr.sin_port = htons(MDNS_PORT);
        inet_pton(AF_INET, MDNS_ADDR4, &addr.sin_addr);
    }

    sendto(mdnsd->sock_fd4, (const char *) packet->bytes, (int) packet->length, 0,
           (struct sockaddr *) &addr, sizeof(addr));
}

static void mdns_send_packet6(mdnsd_t *mdnsd, const mdns_packet_t *packet,
                              const struct sockaddr_in6 *to)
{
    struct sockaddr_in6 addr;

    if (mdnsd->sock_fd6 == -1 || !packet->length) {
        return;
    }

    if (to) {
        addr = *to;
    } else {
        memset(&addr, 0, sizeof(addr));
        addr.sin6_family = AF_INET6;
        addr.sin6_port = htons(MDNS_PORT);
        addr.sin6_scope_id = mdnsd->ipv6_scope_id;
        inet_pton(AF_INET6, MDNS_ADDR6, &addr.sin6_addr);
    }

    sendto(mdnsd->sock_fd6, (const char *) packet->bytes, (int) packet->length, 0,
           (struct sockaddr *) &addr, sizeof(addr));
}

static void mdns_send_service_one(mdnsd_t *mdnsd, const mdnsd_service_t *service,
                                  int include_host, uint32_t ttl,
                                  mdns_family_t family, const void *to)
{
    mdns_packet_t packet;

    if (service->registered &&
        !mdns_build_response(mdnsd, &packet, service, include_host, ttl,
                             family)) {
        if (family == MDNS_FAMILY_IPV4) {
            mdns_send_packet4(mdnsd, &packet, (const struct sockaddr_in *) to);
        } else {
            mdns_send_packet6(mdnsd, &packet, (const struct sockaddr_in6 *) to);
        }
    }
}

static void mdns_send_response_one(mdnsd_t *mdnsd, int include_airplay,
                                   int include_raop, int include_host,
                                   uint32_t ttl, mdns_family_t family,
                                   const void *to)
{
    mdns_packet_t packet;

    if (include_airplay && include_raop &&
        mdnsd->airplay.registered && mdnsd->raop.registered &&
        !mdns_build_combined_response(mdnsd, &packet, include_airplay,
                                      include_raop, include_host, ttl,
                                      family)) {
        if (family == MDNS_FAMILY_IPV4) {
            mdns_send_packet4(mdnsd, &packet, (const struct sockaddr_in *) to);
        } else {
            mdns_send_packet6(mdnsd, &packet, (const struct sockaddr_in6 *) to);
        }
        return;
    }

    if (include_airplay) {
        mdns_send_service_one(mdnsd, &mdnsd->airplay, include_host, ttl,
                              family, to);
    }
    if (include_raop) {
        mdns_send_service_one(mdnsd, &mdnsd->raop, include_host, ttl,
                              family, to);
    }
    if (include_host && !include_airplay && !include_raop &&
        !mdns_build_response(mdnsd, &packet, NULL, 1, ttl, family)) {
        if (family == MDNS_FAMILY_IPV4) {
            mdns_send_packet4(mdnsd, &packet, (const struct sockaddr_in *) to);
        } else {
            mdns_send_packet6(mdnsd, &packet, (const struct sockaddr_in6 *) to);
        }
    }
}

/*
 * IPv4: je Netzwerkkarte mit deren eigener Adresse senden. Mehrfach-Antworten (Multicast)
 * gehen über jede aktive Karte; eine direkte Antwort (Unicast) über die Karte im selben
 * Teilnetz wie der Fragende.
 */
static int mdns_iface_for(const mdnsd_t *mdnsd, const struct sockaddr_in *to)
{
    for (int i = 0; to && i < mdnsd->n_ifaces; i++) {
        if (((to->sin_addr.s_addr ^ mdnsd->ifaces[i].addr) & mdnsd->ifaces[i].mask) == 0) {
            return i;
        }
    }
    for (int i = 0; i < mdnsd->n_ifaces; i++) {
        if (mdns_iface_active(mdnsd, i)) {
            return i;
        }
    }
    return -1;
}

static void mdns_use_iface(mdnsd_t *mdnsd, int i)
{
    struct in_addr iface;
    mdnsd->ipv4_addr = mdnsd->ifaces[i].addr;
    iface.s_addr = mdnsd->ifaces[i].addr;
    setsockopt(mdnsd->sock_fd4, IPPROTO_IP, IP_MULTICAST_IF, (const char *) &iface, sizeof(iface));
}

static void mdns_send_service_locked(mdnsd_t *mdnsd, const mdnsd_service_t *service,
                                     int include_host, uint32_t ttl,
                                     mdns_family_t family, const void *to)
{
    if (family == MDNS_FAMILY_IPV6 && ttl && !mdns_ipv6_active(mdnsd)) {
        return;
    }
    if (family != MDNS_FAMILY_IPV4 || mdnsd->n_ifaces == 0) {
        mdns_send_service_one(mdnsd, service, include_host, ttl, family, to);
        return;
    }
    if (to) {
        int i = mdns_iface_for(mdnsd, (const struct sockaddr_in *) to);
        if (i >= 0) {
            mdns_use_iface(mdnsd, i);
            mdns_send_service_one(mdnsd, service, include_host, ttl, family, to);
        }
        return;
    }
    for (int i = 0; i < mdnsd->n_ifaces; i++) {
        if (mdns_iface_active(mdnsd, i)) {
            mdns_use_iface(mdnsd, i);
            mdns_send_service_one(mdnsd, service, include_host, ttl, family, NULL);
        }
    }
}

static void mdns_send_response_locked(mdnsd_t *mdnsd, int include_airplay,
                                      int include_raop, int include_host,
                                      uint32_t ttl, mdns_family_t family,
                                      const void *to)
{
    if (family == MDNS_FAMILY_IPV6 && ttl && !mdns_ipv6_active(mdnsd)) {
        return;
    }
    if (family != MDNS_FAMILY_IPV4 || mdnsd->n_ifaces == 0) {
        mdns_send_response_one(mdnsd, include_airplay, include_raop, include_host, ttl, family, to);
        return;
    }
    if (to) {
        int i = mdns_iface_for(mdnsd, (const struct sockaddr_in *) to);
        if (i >= 0) {
            mdns_use_iface(mdnsd, i);
            mdns_send_response_one(mdnsd, include_airplay, include_raop, include_host, ttl, family, to);
        }
        return;
    }
    for (int i = 0; i < mdnsd->n_ifaces; i++) {
        if (mdns_iface_active(mdnsd, i)) {
            mdns_use_iface(mdnsd, i);
            mdns_send_response_one(mdnsd, include_airplay, include_raop, include_host, ttl, family, NULL);
        }
    }
}

/* Netzwerkkarten neu einlesen; neue Karten der Gruppe beitreten. Gibt 1 zurück, wenn sich etwas änderte. */
static int mdns_refresh_ifaces_locked(mdnsd_t *mdnsd)
{
    mdns_iface_t now[MDNS_MAX_IFACES];
    int had_usb = mdns_has_usb(mdnsd);
    int first = mdnsd->n_ifaces == 0;
    int n;
    int changed;

    memset(now, 0, sizeof(now));
    n = mdns_scan_ipv4(now, MDNS_MAX_IFACES);
    changed = n != mdnsd->n_ifaces;
    for (int i = 0; i < n; i++) {
        int found = 0;
        for (int j = 0; j < mdnsd->n_ifaces; j++) {
            if (mdnsd->ifaces[j].addr == now[i].addr && mdnsd->ifaces[j].index == now[i].index &&
                mdnsd->ifaces[j].usb == now[i].usb) {
                now[i].bye = mdnsd->ifaces[j].bye;
                found = 1;
            }
        }
        if (!found) {
            changed = 1;
        }
        if (mdnsd->sock_fd4 != -1) {
            /* Jedes Mal beitreten: Wird das Kabel kurz ab- und wieder angesteckt, kommt dieselbe Adresse
             * zurück, die Mitgliedschaft ist aber weg. Schon Mitglied → Fehler ist egal. */
            struct ip_mreq mreq;
            memset(&mreq, 0, sizeof(mreq));
            inet_pton(AF_INET, MDNS_ADDR4, &mreq.imr_multiaddr);
            mreq.imr_interface.s_addr = now[i].addr;
            if (!found) {
                /* Karte neu oder wieder da: Der Socket kann sich noch für ein Mitglied halten, dann würde
                 * der Beitritt abgelehnt und Fragen kämen nie an. Deshalb zuerst austreten. */
                setsockopt(mdnsd->sock_fd4, IPPROTO_IP, IP_DROP_MEMBERSHIP, (const char *) &mreq, sizeof(mreq));
            }
            setsockopt(mdnsd->sock_fd4, IPPROTO_IP, IP_ADD_MEMBERSHIP, (const char *) &mreq, sizeof(mreq));
        }
    }
    memcpy(mdnsd->ifaces, now, sizeof(now));
    mdnsd->n_ifaces = n;
    if (changed) {
        int has_usb = mdns_has_usb(mdnsd);
        for (int i = 0; i < n; i++) {
            uint32_t a = ntohl(now[i].addr);
            fprintf(stderr, "[mdns] Netzwerk %u.%u.%u.%u (%s)%s%s\n", a >> 24, (a >> 16) & 255, (a >> 8) & 255, a & 255,
                    now[i].desc, now[i].usb ? " [USB]" : "", mdns_iface_active(mdnsd, i) ? "" : " – USB hat Vorrang");
            /* Kabel neu da: Das iPhone kennt den PC evtl. noch aus dem WLAN und nähme sonst weiter das WLAN.
             * Beim Start (first) auch abmelden: der vorige Dienst kann sich dort noch angekündigt haben. */
            if (!has_usb) {
                mdnsd->ifaces[i].bye = 0;
            } else if (!now[i].usb && (first || !had_usb)) {
                mdnsd->ifaces[i].bye = 1;
            }
        }
        if (!has_usb) {
            mdnsd->usb_asked = 0;
        }
        fflush(stderr);
    }
    return changed;
}

/* Wie frisch gestartet: neue Sockets, der Gruppe auf allen Karten neu beitreten. Nach dem Standby halten sich die
 * alten evtl. noch für Mitglieder, während Router und Netzwerkkarte davon nichts mehr wissen. */
static void mdns_reopen_locked(mdnsd_t *mdnsd)
{
    int fd4 = mdns_open_socket4(0);
    int fd6;

    if (fd4 >= 0) {
        if (mdnsd->sock_fd4 != -1) {
            CLOSESOCKET(mdnsd->sock_fd4);
        }
        mdnsd->sock_fd4 = fd4;
    } /* sonst mit dem alten weiter */
    for (int i = 0; i < mdnsd->n_ifaces && mdnsd->sock_fd4 != -1; i++) {
        struct ip_mreq mreq;
        memset(&mreq, 0, sizeof(mreq));
        inet_pton(AF_INET, MDNS_ADDR4, &mreq.imr_multiaddr);
        mreq.imr_interface.s_addr = mdnsd->ifaces[i].addr;
        if (fd4 < 0) {
            setsockopt(mdnsd->sock_fd4, IPPROTO_IP, IP_DROP_MEMBERSHIP, (const char *) &mreq, sizeof(mreq));
        }
        setsockopt(mdnsd->sock_fd4, IPPROTO_IP, IP_ADD_MEMBERSHIP, (const char *) &mreq, sizeof(mreq));
    }

    /* IPv6 (nur Linux) hat dabei evtl. eine andere Adresse bekommen */
    if (mdns_get_default_ipv6(mdnsd->ipv6_addr, &mdnsd->ipv6_scope_id)) {
        fd6 = mdns_open_socket6(mdnsd->ipv6_scope_id);
        if (fd6 >= 0) {
            if (mdnsd->sock_fd6 != -1) {
                CLOSESOCKET(mdnsd->sock_fd6);
            }
            mdnsd->sock_fd6 = fd6;
        }
    }
}

/* Ankündigung noch fünfmal wiederholen (nach 0,25 / 0,75 / 1,75 / 3,75 / 7,75 s): Direkt nach dem Einstecken
 * leitet das iPhone die erste oft noch nicht weiter, am Kabel ohne Hotspot hat es dann noch keine Adresse,
 * und im WLAN geht ein Rundruf leicht verloren. */
static void mdns_schedule_announce(mdnsd_t *mdnsd)
{
    mdnsd->announces_left = 5;
    mdnsd->announce_gap = 250;
    mdnsd->next_announce = mdns_now_ms() + mdnsd->announce_gap;
}

/* Im WLAN abmelden, sobald USB übernommen hat und gerade nicht gespiegelt wird */
static void mdns_send_byes_locked(mdnsd_t *mdnsd)
{
    if (mdnsd->hold || (!mdnsd->airplay.registered && !mdnsd->raop.registered)) {
        return;
    }
    for (int i = 0; i < mdnsd->n_ifaces; i++) {
        if (mdnsd->ifaces[i].bye) {
            mdnsd->ifaces[i].bye = 0;
            mdns_use_iface(mdnsd, i);
            mdns_send_response_one(mdnsd, 1, 1, 1, 0, MDNS_FAMILY_IPV4, NULL);
        }
    }
}

/* Karte, über die eine Frage kam, falls sie wegen USB pausiert ist (sonst -1) */
static int mdns_paused_iface(const mdnsd_t *mdnsd, const struct sockaddr_in *from)
{
    int i = mdns_iface_for(mdnsd, from);
    return i >= 0 && !mdns_iface_active(mdnsd, i) ? i : -1;
}

static int mdns_usb_asked_recently(const mdnsd_t *mdnsd, uint64_t now)
{
    return mdnsd->usb_asked && now - mdnsd->usb_asked < MDNS_USB_ASKED_MS;
}

/* Frage aus dem pausierten WLAN vormerken: Das iPhone am Kabel fragt zugleich über das Kabel, dann entfällt die Antwort */
static void mdns_ask_later(mdnsd_t *mdnsd, const struct sockaddr_in *from, int airplay, int raop, int host, int direct)
{
    uint64_t now = mdns_now_ms();
    int slot = -1;

    if (mdns_usb_asked_recently(mdnsd, now)) {
        return;
    }
    for (int i = 0; i < MDNS_MAX_SERVED; i++) {
        if (mdnsd->asks[i].used && mdnsd->asks[i].from.sin_addr.s_addr == from->sin_addr.s_addr &&
            mdnsd->asks[i].from.sin_port == from->sin_port) {
            mdnsd->asks[i].airplay |= airplay;
            mdnsd->asks[i].raop |= raop;
            mdnsd->asks[i].host |= host;
            mdnsd->asks[i].direct |= direct;
            return;
        }
        if (!mdnsd->asks[i].used && slot < 0) {
            slot = i;
        }
    }
    if (slot < 0) {
        return; /* sehr viele Fragende auf einmal: sie fragen von selbst noch einmal */
    }
    mdnsd->asks[slot].used = 1;
    mdnsd->asks[slot].due = now + MDNS_ASK_WAIT_MS;
    mdnsd->asks[slot].from = *from;
    mdnsd->asks[slot].airplay = airplay;
    mdnsd->asks[slot].raop = raop;
    mdnsd->asks[slot].host = host;
    mdnsd->asks[slot].direct = direct;
}

static void mdns_answer_asks_locked(mdnsd_t *mdnsd)
{
    uint64_t now = mdns_now_ms();

    for (int k = 0; k < MDNS_MAX_SERVED; k++) {
        mdns_ask_t *ask = &mdnsd->asks[k];
        int i;
        int served = 0;
        int oldest = 0;

        if (!ask->used || now < ask->due) {
            continue;
        }
        ask->used = 0;
        i = mdns_iface_for(mdnsd, &ask->from);
        if (i < 0 || mdns_usb_asked_recently(mdnsd, now)) {
            continue; /* das Gerät hängt am Kabel und hat dort schon seine Antwort */
        }
        for (int j = 0; j < MDNS_MAX_SERVED; j++) {
            if (mdnsd->served[j].addr == ask->from.sin_addr.s_addr && now - mdnsd->served[j].at < MDNS_SERVED_MS) {
                served = 1;
            }
            if (mdnsd->served[j].at < mdnsd->served[oldest].at) {
                oldest = j;
            }
        }
        mdns_use_iface(mdnsd, i);
        if (ask->direct) {
            /* nur an den Fragenden: das iPhone am Kabel soll die WLAN-Adresse nicht mitbekommen */
            mdns_send_response_one(mdnsd, ask->airplay, ask->raop, ask->host, MDNSD_TTL_SERVICE, MDNS_FAMILY_IPV4, &ask->from);
            if (!served) {
                mdnsd->served[oldest].addr = ask->from.sin_addr.s_addr;
            }
            for (int j = 0; j < MDNS_MAX_SERVED; j++) {
                if (mdnsd->served[j].addr == ask->from.sin_addr.s_addr) {
                    mdnsd->served[j].at = now;
                }
            }
        } else if (!served) {
            mdns_send_response_one(mdnsd, ask->airplay, ask->raop, ask->host, MDNS_TTL_PAUSED, MDNS_FAMILY_IPV4, NULL);
        }
    }
}

static void mdns_announce_locked(mdnsd_t *mdnsd, uint32_t ttl)
{
    mdns_send_response_locked(mdnsd, 1, 1, 1, ttl, MDNS_FAMILY_IPV4, NULL);
    mdns_send_response_locked(mdnsd, 1, 1, 1, ttl, MDNS_FAMILY_IPV6, NULL);
}

static int mdns_question_matches_service(const mdnsd_t *mdnsd, const char *name,
                                         uint16_t type, int *airplay, int *raop,
                                         int *host)
{
    if (mdns_name_equals(name, "_services._dns-sd._udp.local") &&
        mdns_query_type_matches(type, DNS_TYPE_PTR)) {
        if (mdnsd->airplay.registered) {
            *airplay = 1;
        }
        if (mdnsd->raop.registered) {
            *raop = 1;
        }
        return *airplay || *raop;
    }

    if (mdnsd->airplay.registered &&
        ((mdns_name_equals(name, mdnsd->airplay.type) &&
          mdns_query_type_matches(type, DNS_TYPE_PTR)) ||
         (mdns_name_equals(name, mdnsd->airplay.name) &&
          (mdns_query_type_matches(type, DNS_TYPE_TXT) ||
           mdns_query_type_matches(type, DNS_TYPE_SRV))))) {
        *airplay = 1;
        *host = 1;
        return 1;
    }

    if (mdnsd->raop.registered &&
        ((mdns_name_equals(name, mdnsd->raop.type) &&
          mdns_query_type_matches(type, DNS_TYPE_PTR)) ||
         (mdns_name_equals(name, mdnsd->raop.name) &&
          (mdns_query_type_matches(type, DNS_TYPE_TXT) ||
           mdns_query_type_matches(type, DNS_TYPE_SRV))))) {
        *raop = 1;
        *host = 1;
        return 1;
    }

    if (mdns_name_equals(name, mdnsd->host_name) &&
        (mdns_query_type_matches(type, DNS_TYPE_A) ||
         mdns_query_type_matches(type, DNS_TYPE_AAAA))) {
        *host = 1;
        return 1;
    }

    return 0;
}

/* Wert eines Eintrags („deviceid=…“) aus einem TXT-Datensatz. Rückgabe: Länge, 0 = nicht dabei */
static size_t mdns_txt_value(const unsigned char *txt, size_t length, const char *key, char *out, size_t out_len)
{
    size_t key_len = strlen(key);

    for (size_t pos = 0; pos < length; pos += 1 + txt[pos]) {
        size_t n = txt[pos];
        if (pos + 1 + n > length) {
            break;
        }
        if (n > key_len && txt[pos + 1 + key_len] == '=' && !memcmp(txt + pos + 1, key, key_len)) {
            n -= key_len + 1;
            if (n >= out_len) {
                break;
            }
            memcpy(out, txt + pos + 2 + key_len, n);
            out[n] = '\0';
            return n;
        }
    }
    return 0;
}

/* Meldet sich ein anderer PC mit demselben Namen? Am iPhone stünde sonst nur ein Eintrag, und welcher PC sich
 * meldet, wäre Zufall. Der mit der größeren Gerätekennung weicht aus, so tun es nie beide zugleich. Der andere
 * kündigt sich noch einmal an, damit ein gerade erst gestarteter PC davon erfährt. */
static void mdns_check_conflict(mdnsd_t *mdnsd, const unsigned char *bytes, size_t length)
{
    size_t offset = 12;
    char name[MDNSD_MAX_NAME];
    char own[32];
    char other[32];
    unsigned int questions = mdns_read_u16(bytes + 4);
    unsigned int records = mdns_read_u16(bytes + 6) + mdns_read_u16(bytes + 8) + mdns_read_u16(bytes + 10);

    MUTEX_LOCK(mdnsd->mutex);
    if (!mdnsd->airplay.registered ||
        !mdns_txt_value(mdnsd->airplay.txt.bytes, (size_t) mdnsd->airplay.txt.length, "deviceid", own, sizeof(own))) {
        records = 0;
    }
    while (records && questions) {
        if (mdns_read_name(bytes, length, &offset, name, sizeof(name))) {
            records = 0;
        }
        offset += 4;
        questions--;
    }
    for (; records; records--) {
        uint16_t type;
        size_t rdlength;

        if (mdns_read_name(bytes, length, &offset, name, sizeof(name)) || offset + 10 > length) {
            break;
        }
        type = mdns_read_u16(bytes + offset);
        rdlength = mdns_read_u16(bytes + offset + 8);
        offset += 10;
        if (offset + rdlength > length) {
            break;
        }
        if (type == DNS_TYPE_TXT && mdns_name_equals(name, mdnsd->airplay.name) &&
            mdns_txt_value(bytes + offset, rdlength, "deviceid", other, sizeof(other)) && strcmp(own, other)) {
            if (strcmp(own, other) > 0) {
                mdnsd->conflict = 1;
            } else if (mdnsd->announces_left == 0) {
                mdns_schedule_announce(mdnsd);
            }
        }
        offset += rdlength;
    }
    MUTEX_UNLOCK(mdnsd->mutex);
}

static void mdns_handle_query(mdnsd_t *mdnsd, const unsigned char *bytes,
                              size_t length, mdns_family_t family,
                              const void *from, int from_port)
{
    uint16_t flags;
    uint16_t qdcount;
    size_t offset = 12;
    int include_airplay = 0;
    int include_raop = 0;
    int include_host = 0;
    int unicast_reply = 0;

    if (length < 12) {
        return;
    }

    flags = mdns_read_u16(bytes + 2);
    if (flags & 0x8000) {
        mdns_check_conflict(mdnsd, bytes, length);
        return;
    }

    qdcount = mdns_read_u16(bytes + 4);

    MUTEX_LOCK(mdnsd->mutex);
    for (uint16_t i = 0; i < qdcount; i++) {
        char name[MDNSD_MAX_NAME];
        uint16_t type;
        uint16_t cls;

        if (mdns_read_name(bytes, length, &offset, name, sizeof(name)) ||
            offset + 4 > length) {
            break;
        }
        type = mdns_read_u16(bytes + offset);
        cls = mdns_read_u16(bytes + offset + 2);
        offset += 4;

        if (cls & DNS_UNICAST_RESPONSE) {
            unicast_reply = 1;
        }
        mdns_question_matches_service(mdnsd, name, type, &include_airplay,
                                      &include_raop, &include_host);
    }

    if ((include_airplay || include_raop || include_host) && family == MDNS_FAMILY_IPV4 && from &&
        mdns_has_usb(mdnsd)) {
        const struct sockaddr_in *peer = (const struct sockaddr_in *) from;
        if (mdns_paused_iface(mdnsd, peer) >= 0) {
            mdns_ask_later(mdnsd, peer, include_airplay, include_raop, include_host,
                           unicast_reply || from_port != htons(MDNS_PORT));
            MUTEX_UNLOCK(mdnsd->mutex);
            return;
        }
        /* eigene Rundfragen dieses PCs (Schleife) zählen nicht als Frage vom iPhone */
        if (mdns_iface_for(mdnsd, peer) >= 0 &&
            peer->sin_addr.s_addr != mdnsd->ifaces[mdns_iface_for(mdnsd, peer)].addr) {
            mdnsd->usb_asked = mdns_now_ms();
        }
    }

    if (include_airplay || include_raop || include_host) {
        mdns_send_response_locked(mdnsd, include_airplay, include_raop,
                                  include_host, MDNSD_TTL_SERVICE, family,
                                  NULL);
        if (from && (unicast_reply || from_port != htons(MDNS_PORT))) {
            mdns_send_response_locked(mdnsd, include_airplay, include_raop,
                                      include_host, MDNSD_TTL_SERVICE, family,
                                      from);
        }
    }
    MUTEX_UNLOCK(mdnsd->mutex);
}

static THREAD_RETVAL mdns_thread(void *arg)
{
    mdnsd_t *mdnsd = arg;

    int failures = 0; /* select-Fehler in Folge */

    for (;;) {
        fd_set rfds;
        struct timeval tv;
        int fd4;
        int fd6;
        int max_fd = -1;
        int running;
        int ret;

        MUTEX_LOCK(mdnsd->mutex);
        if (mdnsd->running) {
            uint64_t now = mdns_now_ms();
            uint64_t gap = mdnsd->last_run ? now - mdnsd->last_run : 0;
            int woke = gap > MDNS_WAKE_MS;
            int step = 0;
#ifdef _WIN32
            if (InterlockedExchange(&mdns_resumed, 0)) {
                woke = 1;
            }
#endif
            mdnsd->last_run = now;
            if (woke) {
                fprintf(stderr, "[mdns] PC war im Standby (%.0f s), melde mich neu an\n", (double) gap / 1000);
                fflush(stderr);
                mdnsd->woke_at = now;
                mdnsd->wake_step = 0;
                if (gap > mdnsd->slept) {
                    mdnsd->slept = gap;
                }
            }
            if (mdnsd->woke_at && now - mdnsd->woke_at >= mdns_wake_steps[mdnsd->wake_step]) {
                step = 1;
                if (++mdnsd->wake_step == MDNS_WAKE_STEPS) {
                    mdnsd->woke_at = 0;
                }
                mdns_reopen_locked(mdnsd);
                mdnsd->next_refresh = now;
            }
#ifdef _WIN32
            if (InterlockedExchange(&mdns_net_changed, 0)) {
                mdnsd->next_refresh = now;
            }
#endif
            /* neue Netzwerkkarte (z. B. iPhone per USB eingesteckt)? Dann sofort ankündigen */
            if (now >= mdnsd->next_refresh) {
                mdnsd->next_refresh = now + MDNS_REFRESH_MS;
                if (mdns_refresh_ifaces_locked(mdnsd) || step) {
                    mdns_announce_locked(mdnsd, MDNSD_TTL_SERVICE);
                    mdns_schedule_announce(mdnsd);
                }
            }
            if (mdnsd->announces_left > 0 && now >= mdnsd->next_announce) {
                mdnsd->announces_left--;
                mdnsd->announce_gap *= 2;
                mdnsd->next_announce = now + mdnsd->announce_gap;
                mdns_announce_locked(mdnsd, MDNSD_TTL_SERVICE);
            }
            mdns_send_byes_locked(mdnsd);
            mdns_answer_asks_locked(mdnsd);
        }
        fd4 = mdnsd->sock_fd4;
        fd6 = mdnsd->sock_fd6;
        running = mdnsd->running;
        MUTEX_UNLOCK(mdnsd->mutex);

        if (!running || (fd4 == -1 && fd6 == -1)) {
            break;
        }

        FD_ZERO(&rfds);
        if (fd4 != -1) {
            FD_SET(fd4, &rfds);
            max_fd = fd4;
        }
        if (fd6 != -1) {
            FD_SET(fd6, &rfds);
            if (fd6 > max_fd) {
                max_fd = fd6;
            }
        }
        tv.tv_sec = 0;
        tv.tv_usec = MDNS_TICK_MS * 1000;

        ret = select(max_fd + 1, &rfds, NULL, NULL, &tv);
        if (ret < 0) {
            /* Socket kaputt (z. B. Netzwerk von Windows neu aufgesetzt): ohne Pause liefe diese Schleife mit
             * voller Last, und der PC wäre am iPhone nicht mehr zu finden. Nach kurzer Zeit neu öffnen. */
            mdns_pause_ms(MDNS_TICK_MS);
            if (++failures % 10 == 0) {
                fprintf(stderr, "[mdns] Netzwerk antwortet nicht, melde mich neu an\n");
                fflush(stderr);
                MUTEX_LOCK(mdnsd->mutex);
                mdnsd->woke_at = mdns_now_ms(); /* wie nach dem Standby: neue Sockets, neu ankündigen */
                mdnsd->wake_step = 0;
                MUTEX_UNLOCK(mdnsd->mutex);
            }
            continue;
        }
        failures = 0;
        if (ret > 0 && fd4 != -1 && FD_ISSET(fd4, &rfds)) {
            unsigned char buffer[MDNS_MAX_PACKET];
            struct sockaddr_in from;
            socklen_t from_len = sizeof(from);
            int received = (int) recvfrom(fd4, (char *) buffer, sizeof(buffer), 0,
                                          (struct sockaddr *) &from, &from_len);
            if (received > 0) {
                mdns_handle_query(mdnsd, buffer, (size_t) received,
                                  MDNS_FAMILY_IPV4, &from, from.sin_port);
            }
        }
        if (ret > 0 && fd6 != -1 && FD_ISSET(fd6, &rfds)) {
            unsigned char buffer[MDNS_MAX_PACKET];
            struct sockaddr_in6 from;
            socklen_t from_len = sizeof(from);
            int received = (int) recvfrom(fd6, (char *) buffer, sizeof(buffer), 0,
                                          (struct sockaddr *) &from, &from_len);
            if (received > 0) {
                mdns_handle_query(mdnsd, buffer, (size_t) received,
                                  MDNS_FAMILY_IPV6, &from, from.sin6_port);
            }
        }
    }

    return NULL;
}

int mdnsd_txt_add(mdnsd_txt_t *txt, const char *key, const char *value)
{
    char item[256];
    int length = snprintf(item, sizeof(item), "%s=%s", key, value ? value : "");

    if (length < 0 || length > 255 ||
        txt->length + length + 1 > (int) sizeof(txt->bytes)) {
        return -1;
    }

    txt->bytes[txt->length++] = (unsigned char) length;
    memcpy(txt->bytes + txt->length, item, (size_t) length);
    txt->length += length;
    return 0;
}

mdnsd_t *mdnsd_init(const char *host_name)
{
    mdnsd_t *mdnsd = calloc(1, sizeof(*mdnsd));
    if (!mdnsd) {
        return NULL;
    }

    snprintf(mdnsd->host_name, sizeof(mdnsd->host_name), "%s",
             host_name && *host_name ? host_name : "UxPlay.local");
    mdnsd->sock_fd4 = -1;
    mdnsd->sock_fd6 = -1;
    MUTEX_CREATE(mdnsd->mutex);
    the_mdnsd = mdnsd;
    return mdnsd;
}

void mdnsd_destroy(mdnsd_t *mdnsd)
{
    if (!mdnsd) {
        return;
    }

    the_mdnsd = NULL;
    mdnsd_stop(mdnsd);
    MUTEX_DESTROY(mdnsd->mutex);
    free(mdnsd);
}

int mdnsd_start(mdnsd_t *mdnsd)
{
    if (!mdnsd) {
        return -1;
    }

    MUTEX_LOCK(mdnsd->mutex);
    if (mdnsd->running) {
        MUTEX_UNLOCK(mdnsd->mutex);
        return 0;
    }

    int error4 = 0;
    int error6 = 0;

    mdnsd->ipv4_addr = mdns_get_default_ipv4();
    mdns_get_default_ipv6(mdnsd->ipv6_addr, &mdnsd->ipv6_scope_id);

    /* ein Empfangs-Socket für alle Karten, Gruppe auf jeder Karte beitreten */
    mdnsd->sock_fd4 = mdns_open_socket4(0);
    if (mdnsd->sock_fd4 < 0) {
        error4 = mdnsd->sock_fd4;
        mdnsd->sock_fd4 = -1;
    } else {
        mdnsd->n_ifaces = 0;
        mdns_refresh_ifaces_locked(mdnsd);
        if (mdnsd->n_ifaces == 0 && mdnsd->ipv4_addr) {
            /* Ersatz: nur die Standard-Adresse wie im Original */
            mdnsd->ifaces[0].addr = mdnsd->ipv4_addr;
            mdnsd->ifaces[0].mask = htonl(0xffffff00u);
            mdnsd->ifaces[0].usb = 0;
            snprintf(mdnsd->ifaces[0].desc, sizeof(mdnsd->ifaces[0].desc), "Standard");
            mdnsd->n_ifaces = 1;
        }
    }

    mdnsd->sock_fd6 = mdns_open_socket6(mdnsd->ipv6_scope_id);
    if (mdnsd->sock_fd6 < 0) {
        error6 = mdnsd->sock_fd6;
        mdnsd->sock_fd6 = -1;
    }

    if (mdnsd->sock_fd4 == -1 && mdnsd->sock_fd6 == -1) {
        MUTEX_UNLOCK(mdnsd->mutex);
        return error4 ? error4 : error6;
    }

    mdnsd->running = 1;
    mdnsd->last_run = 0;
    mdnsd->woke_at = 0;
#ifdef _WIN32
    if (!mdnsd->power_watch) {
        mdnsd->power_watch = mdns_watch_power();
        if (!mdnsd->power_watch) {
            fprintf(stderr, "[mdns] Windows meldet das Aufwachen nicht, erkenne es nur an der Uhr\n");
        }
    }
    if (!mdnsd->net_watch &&
        NotifyUnicastIpAddressChange(AF_INET, mdns_on_net_change, NULL, FALSE, &mdnsd->net_watch) != NO_ERROR) {
        mdnsd->net_watch = NULL; /* dann eben nur der Sekundentakt */
    }
#endif
    mdns_schedule_announce(mdnsd);
    THREAD_CREATE(mdnsd->thread, mdns_thread, mdnsd);
    if (!mdnsd->thread) {
        if (mdnsd->sock_fd4 != -1) {
            CLOSESOCKET(mdnsd->sock_fd4);
            mdnsd->sock_fd4 = -1;
        }
        if (mdnsd->sock_fd6 != -1) {
            CLOSESOCKET(mdnsd->sock_fd6);
            mdnsd->sock_fd6 = -1;
        }
        mdnsd->running = 0;
        MUTEX_UNLOCK(mdnsd->mutex);
        return -1;
    }

    MUTEX_UNLOCK(mdnsd->mutex);
    return 0;
}

void mdnsd_stop(mdnsd_t *mdnsd)
{
    int fd4 = -1;
    int fd6 = -1;
    thread_handle_t thread = 0;

    if (!mdnsd) {
        return;
    }

    MUTEX_LOCK(mdnsd->mutex);
    if (mdnsd->running) {
        mdnsd->running = 0;
        fd4 = mdnsd->sock_fd4;
        fd6 = mdnsd->sock_fd6;
        thread = mdnsd->thread;
        mdnsd->sock_fd4 = -1;
        mdnsd->sock_fd6 = -1;
        mdnsd->thread = 0;
    }
    MUTEX_UNLOCK(mdnsd->mutex);

    if (fd4 != -1) {
        CLOSESOCKET(fd4);
    }
    if (fd6 != -1) {
        CLOSESOCKET(fd6);
    }
    if (thread) {
        THREAD_JOIN(thread);
    }
#ifdef _WIN32
    if (mdnsd->net_watch) {
        CancelMibChangeNotify2(mdnsd->net_watch);
        mdnsd->net_watch = NULL;
    }
#endif
}

void mdnsd_set_services(mdnsd_t *mdnsd, const mdnsd_service_t *airplay,
                        const mdnsd_service_t *raop)
{
    if (!mdnsd) {
        return;
    }

    MUTEX_LOCK(mdnsd->mutex);
    if (airplay) {
        mdnsd->airplay = *airplay;
    } else {
        memset(&mdnsd->airplay, 0, sizeof(mdnsd->airplay));
    }
    if (raop) {
        mdnsd->raop = *raop;
    } else {
        memset(&mdnsd->raop, 0, sizeof(mdnsd->raop));
    }
    MUTEX_UNLOCK(mdnsd->mutex);
}

void mdnsd_announce(mdnsd_t *mdnsd, uint32_t ttl)
{
    if (!mdnsd) {
        return;
    }

    MUTEX_LOCK(mdnsd->mutex);
    mdns_announce_locked(mdnsd, ttl);
    MUTEX_UNLOCK(mdnsd->mutex);
}

void mdnsd_goodbye(mdnsd_t *mdnsd, const mdnsd_service_t *service)
{
    if (!mdnsd || !service) {
        return;
    }

    MUTEX_LOCK(mdnsd->mutex);
    mdns_send_service_locked(mdnsd, service, 0, 0, MDNS_FAMILY_IPV4, NULL);
    mdns_send_service_locked(mdnsd, service, 0, 0, MDNS_FAMILY_IPV6, NULL);
    MUTEX_UNLOCK(mdnsd->mutex);
}

uint64_t mdnsd_slept(void)
{
    uint64_t ms = 0;

    if (the_mdnsd) {
        MUTEX_LOCK(the_mdnsd->mutex);
        ms = the_mdnsd->slept;
        the_mdnsd->slept = 0;
        MUTEX_UNLOCK(the_mdnsd->mutex);
    }
    return ms;
}

int mdnsd_peer_usb(const char *ip)
{
    struct in_addr peer;
    int usb = -1;

    if (!the_mdnsd || !ip || inet_pton(AF_INET, ip, &peer) != 1) {
        return -1;
    }
    MUTEX_LOCK(the_mdnsd->mutex);
    for (int i = 0; i < the_mdnsd->n_ifaces; i++) {
        if (((peer.s_addr ^ the_mdnsd->ifaces[i].addr) & the_mdnsd->ifaces[i].mask) == 0) {
            usb = usb == 1 || the_mdnsd->ifaces[i].usb;
        }
    }
    MUTEX_UNLOCK(the_mdnsd->mutex);
    return usb;
}

void mdnsd_hold(int on)
{
    if (!the_mdnsd) {
        return;
    }
    MUTEX_LOCK(the_mdnsd->mutex);
    the_mdnsd->hold = on;
    MUTEX_UNLOCK(the_mdnsd->mutex);
}

int mdnsd_conflict(void)
{
    int conflict = 0;

    if (the_mdnsd) {
        MUTEX_LOCK(the_mdnsd->mutex);
        conflict = the_mdnsd->conflict;
        the_mdnsd->conflict = 0;
        MUTEX_UNLOCK(the_mdnsd->mutex);
    }
    return conflict;
}
