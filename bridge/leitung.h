/* Leitung zum Gerät: so einstellen, dass das iPhone sein Bild möglichst ungebremst loswird (siehe leitung.c) */
#ifndef LEITUNG_H
#define LEITUNG_H
#include <stddef.h>

/* Ganz am Anfang aufrufen: Der Dienst soll auch laufen, wenn der PC beschäftigt ist */
void line_process_priority(void (*log)(const char *fmt, ...));
/* Aus dem Thread aufrufen, der das Bild empfängt (kostet nach dem ersten Mal nichts) */
void line_thread_priority(void);
/* Messwerte, die das iPhone jede Sekunde schickt (XML), in eine Zeile bringen. Gibt die Länge zurück. */
size_t line_report(const char *xml, char *out, size_t size);
/* Breite für ein Modell aus "iPhone18,1=2622;iPad13,18=2360" lesen, 0 = steht nicht drin */
unsigned line_width(const char *table, const char *model);
#endif
