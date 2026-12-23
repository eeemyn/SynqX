/**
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

#ifndef MDNSD_H
#define MDNSD_H

#include <stdint.h>

#define MDNSD_MAX_NAME 256
#define MDNSD_TXT_MAX 512
#define MDNSD_TTL_SERVICE 4500
/* SynqX: Platzhalter für einen Punkt innerhalb eines Namensteils („PC 2.0“), sonst trennt der Punkt die Teile */
#define MDNSD_DOT '\x01'

typedef struct {
    unsigned char bytes[MDNSD_TXT_MAX];
    int length;
} mdnsd_txt_t;

typedef struct {
    char type[MDNSD_MAX_NAME];
    char name[MDNSD_MAX_NAME];
    unsigned short port;
    mdnsd_txt_t txt;
    int registered;
} mdnsd_service_t;

typedef struct mdnsd_s mdnsd_t;

int mdnsd_txt_add(mdnsd_txt_t *txt, const char *key, const char *value);

mdnsd_t *mdnsd_init(const char *host_name);
void mdnsd_destroy(mdnsd_t *mdnsd);

int mdnsd_start(mdnsd_t *mdnsd);
void mdnsd_stop(mdnsd_t *mdnsd);

void mdnsd_set_services(mdnsd_t *mdnsd, const mdnsd_service_t *airplay,
                        const mdnsd_service_t *raop);
void mdnsd_announce(mdnsd_t *mdnsd, uint32_t ttl);
void mdnsd_goodbye(mdnsd_t *mdnsd, const mdnsd_service_t *service);

/* SynqX: Hängt die Gegenstelle (IPv4 als Text) am USB-Kabel?
 * 1 = USB, 0 = WLAN/LAN, -1 = keine passende Netzwerkkarte (mehr) da. */
int mdnsd_peer_usb(const char *ip);
/* SynqX: Es wird gespiegelt (1) → beim Einstecken eines Kabels im WLAN erst danach abmelden. */
void mdnsd_hold(int on);
/* SynqX: War der PC seit dem letzten Aufruf im Standby? Dauer in ms, sonst 0. */
uint64_t mdnsd_slept(void);
/* SynqX: Heißt seit dem letzten Aufruf ein anderer PC im Netz genauso, und dieser hier soll ausweichen? */
int mdnsd_conflict(void);
struct dnssd_s;
/* SynqX: unter neuem Namen anmelden, die Verbindung bleibt. 0 = geklappt */
int dnssd_rename(struct dnssd_s *dnssd_public, const char *name);

#endif
