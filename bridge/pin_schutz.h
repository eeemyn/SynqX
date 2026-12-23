/* PIN-Schutz: siehe pin_schutz.c */
#ifndef PIN_SCHUTZ_H
#define PIN_SCHUTZ_H

#include <stdbool.h>

/* Einmal beim Start, auch ohne PIN (`on` = false: Kopplungen mit PIN werden dann abgelehnt).
 * `known`: Ist dieser öffentliche Schlüssel (Base64) schon gekoppelt? */
void pin_guard_init(bool on, bool (*known)(const char *pk), void (*log)(const char *fmt, ...));

/* Darf das Gerät, das gerade eine Übertragung anfragt, das? Ohne PIN immer. */
bool pin_guard_allowed(void);

/* Gerät ist jetzt gespeichert: Ab hier entscheidet nur noch die Liste, damit „Geräte vergessen“ sofort wirkt */
void pin_guard_saved(const char *pk);

#endif
