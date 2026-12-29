# Korrekturen an UxPlay, die sich nicht über den Linker lösen lassen (siehe uxplay_schutz.c). Die heruntergeladenen
# Quellen bleiben unverändert: Geändert wird eine Kopie im Build-Ordner. Passt eine Stelle nach einem Wechsel der
# UxPlay-Version nicht mehr, bricht der Build ab, statt die Korrektur still zu verlieren.

set(KORRIGIERT "${CMAKE_BINARY_DIR}/uxplay-korrigiert")

# datei: Name in UxPlay/lib, danach immer abwechselnd alter und neuer Text (der alte darf nur einmal vorkommen)
function(uxplay_korrigieren datei)
  file(READ "${UXPLAY_DIR}/lib/${datei}" text)
  string(REPLACE "\r\n" "\n" text "${text}")
  set(i 1)
  while(i LESS ARGC)
    math(EXPR j "${i} + 1")
    set(alt "${ARGV${i}}")
    set(neu "${ARGV${j}}")
    string(FIND "${text}" "${alt}" first)
    string(FIND "${text}" "${alt}" second REVERSE)
    if(first EQUAL -1 OR NOT first EQUAL second)
      message(FATAL_ERROR "UxPlay hat sich geändert, Korrektur in ${datei} passt nicht mehr:\n${alt}")
    endif()
    string(REPLACE "${alt}" "${neu}" text "${text}")
    math(EXPR i "${i} + 2")
  endwhile()
  # nur bei Änderungen schreiben, sonst würde jedes Mal neu übersetzt
  set(vorher "")
  if(EXISTS "${KORRIGIERT}/${datei}")
    file(READ "${KORRIGIERT}/${datei}" vorher)
  endif()
  if(NOT vorher STREQUAL text)
    file(WRITE "${KORRIGIERT}/${datei}" "${text}")
  endif()
endfunction()

# 1. Server-Thread: Ein einziger Fehler beim Annehmen einer Verbindung (Gegenstelle schon wieder weg, kurz keine
#    freien Sockets) beendete ihn. Der Dienst lief weiter und stand am iPhone in der Liste, nahm aber nie wieder
#    eine Verbindung an. Jetzt versucht er es weiter; hilft das 5 s lang nicht, beendet sich der Dienst, und die
#    App startet ihn neu.
#    Dazu die Uhr: Stellt Windows die Uhrzeit um mehr als eine Minute vor (Abgleich nach dem Start), hielt der
#    Dienst laufende Verbindungen für tot und trennte sie.
uxplay_korrigieren(httpd.c
[=[#include "utils.h"
]=] [=[#include "utils.h"
#include <unistd.h>
#include <time.h>

static int accept_errors = 0;

/* Uhr, die niemand verstellt: für „seit 60 s still“ */
static time_t httpd_seconds(void)
{
    struct timespec t = { 0 };
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec;
}
#define time(ignored) httpd_seconds()

/* ohne diesen Thread ist der Dienst sichtbar, aber nicht erreichbar: beenden, die App startet ihn neu */
static void httpd_give_up(logger_t *logger, const char *why)
{
    logger_log(logger, LOGGER_ERR, "httpd: %s, ending the service", why);
    fflush(stderr);
    _exit(1);
}
]=]
[=[        logger_log(httpd->logger, LOGGER_ERR, "httpd: error in accept: %d %s",
                   sock_err, SOCKET_ERROR_STRING(sock_err));
        return -1;
    }
]=] [=[        if (accept_errors == 0) {
            logger_log(httpd->logger, LOGGER_ERR, "httpd: error in accept: %d %s",
                       sock_err, SOCKET_ERROR_STRING(sock_err));
        }
        if (++accept_errors >= 50) {
            httpd_give_up(httpd->logger, "accept keeps failing");
        }
        usleep(100 * 1000);
        return 1; /* weiter mit den offenen Verbindungen: Schließt sich eine, ist wieder Platz */
    }
    accept_errors = 0;
]=]
[=[                       "httpd error in select: %d %s", sock_err, SOCKET_ERROR_STRING(sock_err));
            break;
]=] [=[                       "httpd error in select: %d %s", sock_err, SOCKET_ERROR_STRING(sock_err));
            httpd_give_up(httpd->logger, "select failed");
]=])

# 2. Bild-Empfang: Schloss das Gerät die Bild-Verbindung, blieb der Socket im Dienst offen, bei jedem Spiegeln
#    einer mehr. Und bei sehr kurzen Kopfdaten las UxPlay einige Bytes hinter dem Paket (Kennung „hvc1“ an Stelle 4).
uxplay_korrigieren(raop_rtp_mirror.c
[=[                FD_CLR(stream_fd, &rfds);
                stream_fd = -1;
]=] [=[                FD_CLR(stream_fd, &rfds);
                CLOSESOCKET(stream_fd);
                stream_fd = -1;
]=]
[=[                payload = malloc(payload_size);
]=] [=[                payload = calloc(1, (size_t) payload_size + 16);
]=])

# 3. Schickt ein Gerät die erste Anfrage auf derselben Verbindung zweimal, liefen Uhrabgleich und Empfang der
#    ersten für immer weiter.
uxplay_korrigieren(raop_handlers.h
[=[        conn->raop_ntp = NULL;
        conn->raop_rtp = NULL;
        conn->raop_rtp_mirror = NULL;
        char remote[40] = { 0 };
]=] [=[        if (conn->raop_rtp) {
            raop_rtp_destroy(conn->raop_rtp);
        }
        if (conn->raop_rtp_mirror) {
            raop_rtp_mirror_destroy(conn->raop_rtp_mirror);
        }
        if (conn->raop_ntp) {
            raop_ntp_destroy(conn->raop_ntp);
        }
        conn->raop_ntp = NULL;
        conn->raop_rtp = NULL;
        conn->raop_rtp_mirror = NULL;
        char remote[40] = { 0 };
]=])
uxplay_korrigieren(raop.c)   # nur kopiert: bindet raop_handlers.h aus dem eigenen Ordner ein

# die Kopien statt der Originale übersetzen
get_target_property(quellen airplay SOURCES)
list(FILTER quellen EXCLUDE REGEX "(^|/)(httpd|raop_rtp_mirror|raop)\\.c$")
foreach(datei httpd.c raop_rtp_mirror.c raop.c)
  list(APPEND quellen "${KORRIGIERT}/${datei}")
endforeach()
set_property(TARGET airplay PROPERTY SOURCES ${quellen})
target_include_directories(airplay PRIVATE "${UXPLAY_DIR}/lib")
