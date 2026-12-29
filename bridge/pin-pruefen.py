"""Prüft Kopplung und PIN-Schutz am fertigen AirPlay-Dienst, mit einem nachgebauten iPhone auf diesem PC.
Aufruf: python pin-pruefen.py Pfad/zu/airplay-bridge(.exe)      (braucht: pip install cryptography)

Der erste Teil geht den Weg eines echten iPhones: PIN eingeben, ausweisen, übertragen, später ohne PIN wiederkommen.
Der zweite Teil versucht, ohne PIN zu übertragen, sie zu erraten oder den Dienst zum Absturz zu bringen.
Zum Schluss: Wie schnell ist der Dienst wieder frei, wenn ein iPhone verschwindet, hält er kaputte Bild-Pakete aus,
und gibt er alles wieder frei?"""
import hashlib
import plistlib
import secrets
import socket
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.asymmetric.x25519 import X25519PrivateKey, X25519PublicKey
from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes

# SRP-6a mit 2048 Bit und SHA-1 (RFC 5054), Sitzungsschlüssel nach Apples Art
N_HEX = """AC6BDB41324A9A9BF166DE5E1389582FAF72B6651987EE07FC3192943DB56050A37329CBB4A099ED8193E0757767A13D
D52312AB4B03310DCD7F48A9DA04FD50E8083969EDB767B0CF6095179A163AB3661A05FBD5FAAAE82918A9962F0B93B855F97993EC975EEAA8
0D740ADBF4FF747359D041D5C33EA71D281E446B14773BCA97B43A23FB801676BD207A436C6481F1D2B9078717461A5B9D32E688F877485445
23B524B0D57D5EA77A2775D2ECFA032CFBDBF52FB3786160279004E57AE6AF874E7303CE53299CCC041C7BC308D82A5698F3A8D0C38271AE35
F8E9DBFBB694B5C803D89F7AE435DE236D525F54759B65E372FCD68EF20FA7111F9E4AFF73"""
N = int("".join(N_HEX.split()), 16)
G = 2


def sha1(*parts):
    return hashlib.sha1(b"".join(parts)).digest()


def raw(n):
    return n.to_bytes((n.bit_length() + 7) // 8, "big")


def aes(key, iv, mode):
    return Cipher(algorithms.AES(key), mode(iv)).encryptor()


class Phone:
    """Eine Verbindung vom iPhone zum Dienst"""

    def __init__(self, port, key):
        self.s = socket.create_connection(("127.0.0.1", port), 10)
        self.s.settimeout(10)
        self.seq = 0
        self.key = key
        self.pk = key.public_key().public_bytes_raw()
        self.id = "AA:BB:CC:" + ":".join(f"{b:02X}" for b in self.pk[:3])

    def ask(self, method, url, body=b"", kind="application/octet-stream"):
        self.seq += 1
        head = f"{method} {url} RTSP/1.0\r\nCSeq: {self.seq}\r\n"
        if body:
            head += f"Content-Type: {kind}\r\nContent-Length: {len(body)}\r\n"
        self.s.sendall(head.encode() + b"\r\n" + body)
        data = b""
        while b"\r\n\r\n" not in data:
            part = self.s.recv(65536)
            if not part:
                raise ConnectionError("Verbindung beendet")
            data += part
        head, data = data.split(b"\r\n\r\n", 1)
        length = 0
        for line in head.split(b"\r\n"):
            if line.lower().startswith(b"content-length:"):
                length = int(line.split(b":")[1])
        while len(data) < length:
            data += self.s.recv(65536)
        return int(head.split()[1]), data

    def plist(self, method, url, content):
        code, data = self.ask(method, url, plistlib.dumps(content, fmt=plistlib.FMT_BINARY), "application/x-apple-binary-plist")
        return code, plistlib.loads(data) if data.startswith(b"bplist") else None

    def begin_pin(self):
        return self.plist("POST", "/pair-setup-pin", {"method": "pin", "user": self.id})

    def confirm(self, session_key):
        """3. Schritt der Kopplung mit dem Geheimnis aus dem 2. Schritt"""
        k = hashlib.sha512(b"Pair-Setup-AES-Key" + session_key).digest()[:16]
        iv = bytearray(hashlib.sha512(b"Pair-Setup-AES-IV" + session_key).digest()[:16])
        iv[15] = (iv[15] + 1) & 0xFF
        enc = aes(k, bytes(iv), modes.GCM)
        epk = enc.update(self.pk) + enc.finalize()
        return self.plist("POST", "/pair-setup-pin", {"epk": epk, "authTag": enc.tag})[0]

    def pair(self, pin):
        """Kopplung mit PIN. Antwort-Code des Schritts, an dem es endet"""
        code, r = self.begin_pin()
        if code != 200:
            return code
        salt, b_pub = r["salt"], int.from_bytes(r["pk"], "big")
        a = secrets.randbits(256)
        a_pub = pow(G, a, N)
        x = int.from_bytes(sha1(salt, sha1(f"{self.id}:{pin}".encode())), "big")
        k = int.from_bytes(sha1(raw(N), G.to_bytes(256, "big")), "big")
        u = int.from_bytes(sha1(a_pub.to_bytes(256, "big"), b_pub.to_bytes(256, "big")), "big")
        s = raw(pow(b_pub - k * pow(G, x, N), a + u * x, N))
        session_key = sha1(s, bytes(4)) + sha1(s, bytes([0, 0, 0, 1]))
        mix = bytes(p ^ q for p, q in zip(sha1(raw(N)), sha1(raw(G))))
        proof = sha1(mix, sha1(self.id.encode()), raw(int.from_bytes(salt, "big")), raw(a_pub), raw(b_pub), session_key)
        code, _ = self.plist("POST", "/pair-setup-pin", {"pk": raw(a_pub), "proof": proof})
        return code if code != 200 else self.confirm(session_key)

    def verify(self):
        """Mit dem eigenen Schlüssel ausweisen. False = der Dienst kennt das Gerät nicht"""
        mine = X25519PrivateKey.generate()
        mine_pub = mine.public_key().public_bytes_raw()
        _, data = self.ask("POST", "/pair-verify", bytes([1, 0, 0, 0]) + mine_pub + self.pk)
        if len(data) != 96:
            return False
        theirs = data[:32]
        secret = mine.exchange(X25519PublicKey.from_public_bytes(theirs))
        k, iv = (hashlib.sha512(t + secret).digest()[:16] for t in (b"Pair-Verify-AES-Key", b"Pair-Verify-AES-IV"))
        enc = aes(k, iv, modes.CTR)
        enc.update(bytes(64))
        code, _ = self.ask("POST", "/pair-verify", bytes(4) + enc.update(self.key.sign(mine_pub + theirs)))
        return code == 200

    def stream(self, clock=9, model="iPhone18,1"):
        """Übertragung anfragen. True = zugelassen (der Dienst meldet das Gerät der App)
        `clock`: UDP-Port, an dem das iPhone die Uhrzeit nennt"""
        code, _ = self.plist("SETUP", "rtsp://127.0.0.1/1", {
            "deviceID": self.id, "name": "Test-iPhone", "model": model, "eiv": bytes(16), "ekey": bytes(72),
            "timingPort": clock, "timingProtocol": "NTP"})
        return code != 401


class Service:
    def __init__(self, exe, data, *extra):
        self.log = data / "log.txt"
        self.err = open(self.log, "ab")
        cmd = [exe, "--name", "Test", "--data", str(data), *extra]
        self.p = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=self.err)
        self.ready = threading.Event()
        self.clients = 0
        threading.Thread(target=self.read, daemon=True).start()
        if not self.ready.wait(20):
            sys.exit("Dienst startet nicht:\n" + self.log.read_text(encoding="utf-8", errors="replace"))
        self.port = int((data / "port.txt").read_text())

    def read(self):
        while len(head := self.p.stdout.read(5)) == 5:
            self.p.stdout.read(int.from_bytes(head[1:], "little"))
            if head[0] == 1:
                self.clients += 1
            if head[0] == 10:
                self.ready.set()

    def reached(self, count):
        """So viele Geräte wurden der App gemeldet. Die Meldung kommt auf einem anderen Weg als die Antwort ans
        iPhone und kann einen Augenblick später eintreffen."""
        end = time.time() + 5
        while self.clients < count and time.time() < end:
            time.sleep(0.02)
        return self.clients == count

    def stop(self):
        self.p.stdin.close()
        code = self.p.wait(20)
        self.err.close()
        return code


failed = []


def check(name, ok):
    print(("ok      " if ok else "FEHLER  ") + name)
    if not ok:
        failed.append(name)


def survives(service, name, attack):
    """Der Versuch darf scheitern, aber der Dienst muss weiterlaufen"""
    try:
        attack(Phone(service.port, Ed25519PrivateKey.generate()))
    except OSError:
        pass
    try:
        code, _ = Phone(service.port, Ed25519PrivateKey.generate()).ask("OPTIONS", "*")
        alive = code == 200
    except OSError:
        alive = False
    check(name, alive and service.p.poll() is None)
    return alive


def broken_video(service, data, header=bytes(8)):
    """Ein Bild-Paket mit falschen Längen schicken (128 Byte Kopf, dann der Inhalt)"""
    def attack(phone):
        phone.stream()
        _, r = phone.plist("SETUP", "rtsp://127.0.0.1/1", {"streams": [{"type": 110, "streamConnectionID": 1}]})
        with socket.create_connection(("127.0.0.1", r["streams"][0]["dataPort"]), 5) as video:
            video.sendall(header.ljust(128, b"\0") + data)
            # ein Bild hinterher, das die Kopfdaten verwendet
            video.sendall((b"\x20" + bytes(7)).ljust(128, b"\0") + bytes(32))
            time.sleep(0.3)
    return attack


def check_video(service):
    h264 = b"\1\x64\0\x1f\xff\xe1"
    def head(size, kind=1, option=0x16):
        return size.to_bytes(4, "little", signed=True) + bytes([kind, 0, option, 1])
    ok = True
    for name, body, size in [
        ("negative Größe", b"", -1), ("riesige Größe", b"", 2**31 - 1),
        ("SPS negativ", h264 + b"\xff\xf0" + bytes(200), None), ("SPS länger als das Paket", h264 + b"\x7f\xff" + bytes(200), None),
        ("SPS und PPS zu groß", h264 + b"\x02\x58" + bytes(601) + b"\x02\x58" + bytes(600), None),
        ("H.265-Kopf zu lang", b"\0\0\0\x20hvc1" + bytes(109) + b"\xa0\0\1\x7f\xff" + bytes(80), None)]:
        ok = ok and survives(service, f"Bild-Paket, {name}: Dienst läuft weiter",
                             broken_video(service, body, head(len(body) if size is None else size)))
    return ok


def check_size(service):
    """Jedes Modell erfährt seine eigene Breite, damit es quer in voller Auflösung schickt"""
    for model, width in [("iPhone18,1", 2622), ("iPhone8,1", 2160), ("iPhone99,1", 2868), ("iPad99,1", 2752), ("Mac1,1", 2160)]:
        phone = Phone(service.port, Ed25519PrivateKey.generate())
        phone.stream(model=model)
        d = plistlib.loads(phone.ask("GET", "/info")[1])["displays"][0]
        check(f"{model} soll {width} Pixel breit schicken", (d["width"], d["widthPixels"], d["height"]) == (width, width, 2160))


def check_report(service):
    """Messwerte, die das iPhone beim Spiegeln schickt, landen lesbar im Protokoll, kaputte schaden nicht"""
    def packet(body):
        return len(body).to_bytes(4, "little") + bytes([5, 0, 0, 0]), body
    good = plistlib.dumps({"fps": 58, "test": {"mbit": 9.5, "stau": False}}, fmt=plistlib.FMT_BINARY)
    ok = True
    for name, body in [("vollständig", good), ("abgeschnitten", good[:-9]), ("Unsinn", bytes(range(256)))]:
        ok = ok and survives(service, f"Messwerte vom Gerät, {name}: Dienst läuft weiter",
                             broken_video(service, body, packet(body)[0]))
    text = service.log.read_text(encoding="utf-8", errors="replace")
    check("Messwerte vom Gerät stehen im Protokoll", "Angaben vom Gerät: fps=58" in text and "stau=nein" in text)
    if sys.platform == "win32":
        check("Bild-Pakete werden sofort bestätigt", "sofortige Bestätigung geht nicht" not in text)
        check("Dienst wird nicht gedrosselt", "Vorrang nur teilweise" not in text)
    return ok


def check_goodbye(service):
    """Das iPhone verschwindet, während der Dienst auf seine Uhrzeit wartet: Ein neues Gerät muss sofort drankommen"""
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as clock:
        clock.bind(("127.0.0.1", 0))
        clock.settimeout(10)
        phone = Phone(service.port, Ed25519PrivateKey.generate())
        phone.stream(clock.getsockname()[1])
        # nach acht schnellen Anfragen wartet der Dienst drei Sekunden bis zur nächsten
        for _ in range(10):
            clock.recv(64)
        phone.s.close()
        begin = time.time()
        Phone(service.port, Ed25519PrivateKey.generate()).ask("OPTIONS", "*")
        took = time.time() - begin
    check(f"nächstes Gerät kommt sofort dran ({took:.1f} s)", took < 1.5)


def open_handles(service):
    """So viele Dateien und Sockets hat der Dienst gerade offen"""
    if sys.platform == "win32":
        import ctypes
        from ctypes import wintypes
        count = wintypes.DWORD()
        ctypes.windll.kernel32.GetProcessHandleCount(wintypes.HANDLE(int(service.p._handle)), ctypes.byref(count))
        return count.value
    return len(list(Path(f"/proc/{service.p.pid}/fd").iterdir()))


def check_sockets(service):
    """Nach jedem Spiegeln muss alles wieder frei sein, auch wenn das iPhone nur die Verbindungen schließt"""
    def mirror():
        phone = Phone(service.port, Ed25519PrivateKey.generate())
        phone.stream()
        _, r = phone.plist("SETUP", "rtsp://127.0.0.1/1", {"streams": [{"type": 110, "streamConnectionID": 1}]})
        with socket.create_connection(("127.0.0.1", r["streams"][0]["dataPort"]), 5) as video:
            video.sendall(bytes(4) + b"\2" + bytes(123))
        time.sleep(0.1)
        phone.s.close()

    def twice():
        phone = Phone(service.port, Ed25519PrivateKey.generate())
        for _ in range(3):
            phone.stream()
        phone.s.close()

    def settled():
        """Der Dienst räumt nebenbei auf: kleinster Wert innerhalb einer Sekunde"""
        counts = []
        for _ in range(10):
            time.sleep(0.1)
            counts.append(open_handles(service))
        return min(counts)
    for name, run in [("Spiegeln", mirror), ("doppelter Anfrage", twice)]:
        run()
        before = settled()
        for _ in range(12):
            run()
        after = settled()
        check(f"nach {name} bleibt nichts offen ({before} -> {after})", after - before < 6)


def check_ports(service):
    """Linux: README und Einrichtungshilfe nennen die Ports 7000 bis 7100 für die Firewall. Alles muss dort liegen."""
    if sys.platform == "win32":
        return
    phone = Phone(service.port, Ed25519PrivateKey.generate())
    phone.stream()
    phone.plist("SETUP", "rtsp://127.0.0.1/1", {"streams": [
        {"type": 110, "streamConnectionID": 1}, {"type": 96, "ct": 8, "spf": 352, "sr": 44100, "controlPort": 9, "usingScreen": True}]})
    own = {str(f.readlink())[8:-1] for f in Path(f"/proc/{service.p.pid}/fd").iterdir() if str(f.readlink()).startswith("socket:")}
    ports = {"tcp": set(), "udp": set()}
    for kind in ports:
        for line in Path(f"/proc/net/{kind}").read_text().splitlines()[1:]:
            f = line.split()
            if f[9] in own and (kind == "udp" or f[3] == "0A"):  # 0A = wartet auf Verbindungen
                ports[kind].add(int(f[1].split(":")[1], 16))
    phone.s.close()
    ports["udp"].discard(5353)
    good = all(7000 <= p <= 7100 for p in ports["tcp"] | ports["udp"])
    check(f"alle Ports liegen im freigegebenen Bereich ({sorted(ports['tcp'])}, {sorted(ports['udp'])})",
          good and len(ports["tcp"]) >= 2 and len(ports["udp"]) >= 3)


def check_accept(exe, data):
    """Kann der Dienst kurz keine Verbindung annehmen, muss er danach trotzdem wieder erreichbar sein (nur Linux:
    Dort lassen sich die freien Sockets begrenzen)"""
    if sys.platform == "win32":
        return
    import resource
    limits = resource.getrlimit(resource.RLIMIT_NOFILE)
    resource.setrlimit(resource.RLIMIT_NOFILE, (14, limits[1]))
    try:
        # der Grenzwert gilt für den Dienst; dieses Programm bekommt seinen gleich zurück
        service = Service(exe, data)
    finally:
        resource.setrlimit(resource.RLIMIT_NOFILE, limits)
    many = [socket.create_connection(("127.0.0.1", service.port), 5) for _ in range(12)]
    time.sleep(1)
    for s in many:
        s.close()
    time.sleep(0.3)
    survives(service, "keine freien Sockets: Dienst ist danach wieder erreichbar", lambda p: None)
    service.stop()


def main(exe):
    new = Ed25519PrivateKey.generate
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as d:
        data = Path(d)
        service = Service(exe, data, "--pin")
        pin = int((data / "pin.txt").read_text())
        wrong = 1000 + (pin - 999) % 9000

        mine = new()
        phone = Phone(service.port, mine)
        check("neues iPhone ist noch unbekannt", not phone.verify())
        phone = Phone(service.port, mine)
        check("falsche PIN wird abgelehnt", phone.pair(wrong) != 200)
        check("richtige PIN gleich danach klappt", phone.pair(pin) == 200)
        check("iPhone weist sich nach der PIN aus", phone.verify())
        check("Übertragung nach PIN ist erlaubt", phone.stream() and service.reached(1))
        phone = Phone(service.port, mine)
        check("gekoppeltes iPhone kommt ohne PIN wieder", phone.verify() and phone.stream() and service.reached(2))

        seen = service.clients
        check("Übertragung ganz ohne Kopplung wird abgelehnt", not Phone(service.port, new()).stream())

        def skip_pin(p):
            p.ask("POST", "/pair-setup", bytes(32))
            p.verify()
            return p.stream()
        check("Kopplung ohne PIN berechtigt nicht", not skip_pin(Phone(service.port, new())))

        def zero_key(p):
            p.begin_pin()
            return p.confirm(bytes(40)) == 200
        check("Schritt 3 ohne Schritt 2 wird abgelehnt", not zero_key(Phone(service.port, new())))
        check("keiner der Versuche kam bis zur App", service.clients == seen)

        ok = survives(service, "Schritt 2 ohne Schritt 1: Dienst läuft weiter",
                      lambda p: p.plist("POST", "/pair-setup-pin", {"pk": bytes(256), "proof": bytes(20)}))
        ok = ok and survives(service, "Schritt 3 ohne Schritt 1: Dienst läuft weiter", lambda p: p.confirm(bytes(40)))

        def zero(p):
            p.begin_pin()
            p.plist("POST", "/pair-setup-pin", {"pk": bytes(256), "proof": bytes(20)})
        ok = ok and survives(service, "Nullwert in Schritt 2: Dienst läuft weiter", zero)
        if ok:
            tries = [Phone(service.port, new()).pair(wrong) for _ in range(5)]
            check("falsche PINs werden abgelehnt", all(t != 200 for t in tries))
            check("nach fünf falschen PINs gibt es eine Pause", Phone(service.port, new()).pair(pin) != 200)
            phone = Phone(service.port, mine)
            check("gekoppeltes iPhone darf trotz Pause", phone.verify() and phone.stream())
        check("Dienst beendet sich sauber", service.stop() == 0)

        service = Service(exe, data, "--size", "2160x2160", "--widths", "iPhone18,1=2622;iPhone8,1=1334")
        check("ohne PIN-Schutz ist die Übertragung frei", Phone(service.port, new()).stream())
        ok = survives(service, "PIN aus, Schritt 1: Dienst läuft weiter", lambda p: p.begin_pin())
        ok = ok and survives(service, "PIN aus, Schritt 2: Dienst läuft weiter",
                             lambda p: p.plist("POST", "/pair-setup-pin", {"pk": bytes(256), "proof": bytes(20)}))
        ok = ok and survives(service, "PIN aus, Schritt 3: Dienst läuft weiter", lambda p: p.confirm(bytes(40)))
        check_size(service)
        ok = ok and check_report(service)
        check_goodbye(service)
        check_sockets(service)
        check_ports(service)
        ok = ok and check_video(service)
        if ok:
            service.stop()
        check_accept(exe, data)
    if failed:
        sys.exit(f"{len(failed)} Prüfungen fehlgeschlagen")


main(sys.argv[1])
