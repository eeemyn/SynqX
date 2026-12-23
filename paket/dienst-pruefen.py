"""Prüft den fertigen AirPlay-Dienst: startet er, behält er nach einem Neustart seinen Port, beendet er sich zügig?
Kommt er mit Sonderzeichen in Ordner und Namen zurecht, und weicht er einem zweiten PC gleichen Namens aus?
Aufruf: python dienst-pruefen.py Pfad/zu/airplay-bridge(.exe)"""
import re
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path


sys.stdout.reconfigure(encoding="utf-8")
sys.stderr.reconfigure(encoding="utf-8")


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


class Named:
    """Dienst unter einem Namen starten und mitschreiben, unter welchen Namen er sich meldet"""

    def __init__(self, exe, data, name):
        data.mkdir()
        cmd = [exe, "--name-hex", name.encode().hex(), "--data", str(data)]
        self.err = open(data / "log.txt", "wb")
        self.p = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=self.err)
        self.names = []
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        while len(head := self.p.stdout.read(5)) == 5:
            body = self.p.stdout.read(int.from_bytes(head[1:], "little"))
            if head[0] == 10:
                self.names.append(body.decode())

    def wait(self, count, secs):
        end = time.time() + secs
        while len(self.names) < count and time.time() < end:
            time.sleep(0.05)
        return self.names

    def stop(self):
        self.p.stdin.close()
        self.p.wait(20)
        self.err.close()


def check_names(exe, folder):
    for i, (name, shown) in enumerate([("Emin 2.0", "Emin 2.0"), ("ü" * 40, "ü" * 25), ("PC-🎮" * 8, "PC-🎮" * 7 + "P"), (".local", "SynqX")]):
        s = Named(exe, folder / f"name{i}", name)
        got = s.wait(1, 20)
        s.stop()
        if got != [shown]:
            sys.exit(f"Aus dem Namen {name} wurde {got} statt {shown}")
    pair = [Named(exe, folder / f"pc{i}", "Zwilling") for i in range(2)]
    end = time.time() + 15
    while time.time() < end and not all(p.names for p in pair) or sum(len(p.names) for p in pair) < 3 and time.time() < end:
        time.sleep(0.05)
    last = sorted(p.names[-1] for p in pair if p.names)
    for p in pair:
        p.stop()
    if last != ["Zwilling", "Zwilling (2)"]:
        for i in range(2):
            print((folder / f"pc{i}" / "log.txt").read_text("utf-8", "replace"))
        sys.exit(f"Zwei PCs mit demselben Namen heißen am Ende {last}")
    print("Namen: lange, mit Punkt und doppelte in Ordnung")


with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as d:
    # Windows-Benutzernamen landen im Pfad: Zeichen, die in keine alte westliche Zeichentabelle passen
    data = Path(d) / "Işık Żółć 测试"
    data.mkdir()
    runs = [run_once(sys.argv[1], data) for _ in range(3)]
    if not (data / "server.pem").exists() or not (data / "mac.txt").exists():
        sys.exit("Der Dienst schreibt nicht in den Datenordner")
    check_names(sys.argv[1], Path(d))
for port, up, down in runs:
    print(f"Port {port}, bereit nach {up:.2f} s, beendet nach {down:.2f} s")
if len({r[0] for r in runs}) != 1:
    sys.exit("Der Port hat sich nach einem Neustart geändert")
if max(r[2] for r in runs) > 2:
    sys.exit("Der Dienst braucht zu lange zum Beenden")
