"""Prüft den fertigen AirPlay-Dienst: startet er, behält er nach einem Neustart seinen Port, beendet er sich zügig?
Aufruf: python dienst-pruefen.py Pfad/zu/airplay-bridge(.exe)"""
import re
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path


def run_once(exe, data):
    log = data / "log.txt"
    with open(log, "wb") as err:
        begin = time.time()
        p = subprocess.Popen([exe, "--name", "Test", "--data", str(data)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=err)
        # hängt der Dienst, endet auch das Lesen
        guard = threading.Timer(20, p.kill)
        guard.start()
        ready = False
        while not ready:
            head = p.stdout.read(5)
            if len(head) < 5:
                break
            p.stdout.read(int.from_bytes(head[1:], "little"))
            ready = head[0] == 10
        up = time.time() - begin
        begin = time.time()
        p.stdin.close()
        p.stdout.read()
        code = p.wait()
        guard.cancel()
    text = log.read_text(encoding="utf-8", errors="replace")
    port = re.search(r"auf Port (\d+)", text)
    if not ready or code != 0 or not port:
        sys.exit(f"Dienst startet nicht (Code {code}):\n{text}")
    if "meldet das Aufwachen nicht" in text:
        sys.exit("Die Meldung nach dem Standby lässt sich nicht einrichten")
    return int(port[1]), up, time.time() - begin


with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as d:
    runs = [run_once(sys.argv[1], Path(d)) for _ in range(3)]
for port, up, down in runs:
    print(f"Port {port}, bereit nach {up:.2f} s, beendet nach {down:.2f} s")
if len({r[0] for r in runs}) != 1:
    sys.exit("Der Port hat sich nach einem Neustart geändert")
if max(r[2] for r in runs) > 2:
    sys.exit("Der Dienst braucht zu lange zum Beenden")
