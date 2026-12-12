# loxMqttViewer

**Deutsch** | [English](README.md)

![LoxMqttViewer](screenshot.jpg)

MQTT Viewer optimiert für die Verwendung mit [loxMqttRelay](https://github.com/Jakob-Gliwa/loxMqttRelay) oder **[Loxberry](https://github.com/LoxBerry-Project/Loxberry)**

- Web-Oberfläche in Rust ([Leptos](https://leptos.dev), läuft als WebAssembly im Browser).
- Der Browser verbindet sich direkt per **MQTT über WebSocket** mit dem Broker, es gibt kein Backend.
- Die spezielle Syntax, die bei den Loxone-Eingängen nötig ist, wird berücksichtigt; JSON-Nachrichten werden aufgeteilt.
- Suchfilter als Regex (Groß-/Kleinschreibung egal) über Topic, Wert und Originalnachricht.
- Schalter „Baumansicht“: Topics hierarchisch nach den `/`-Ebenen gegliedert, Ebenen per Klick auf- und zuklappbar.
- Es werden höchstens 500 Zeilen angezeigt; der Filter durchsucht alle.
- Die Schalter (Loxone-Syntax, Sortierung nach Datum, Baumansicht) werden im Browser und in der Adresse gespeichert (`#lox=1&datum=1&baum=0`).

## Variante 1: Docker Compose

```yaml
services:
  loxmqttviewer:
    container_name: loxMqttViewer
    image: ghcr.io/andreas-strg/loxmqttviewer:latest
    restart: unless-stopped
    ports:
      - 4567:8000
    environment:
      - MQTT_URL=
      - MQTT_USERNAME=
      - MQTT_PASSWORD=
      - WEB_USERNAME=
      - WEB_PASSWORD=
      - TZ=Europe/Berlin
```

Die Seite ist danach unter `http://<Host>:4567` erreichbar.
Alternativ `compose.yaml` aus dem Repo verwenden und die Werte in einer `.env` eintragen (Vorlage: `.env.example`).

| Variable        | Bedeutung                                                                       |
| --------------- | ------------------------------------------------------------------------------- |
| `MQTT_URL`      | z. B. `ws://192.168.178.25:9001/mqtt`, leer = `ws://<Host der Seite>:9001/mqtt` |
| `MQTT_USERNAME` | MQTT-Benutzer                                                                   |
| `MQTT_PASSWORD` | MQTT-Passwort                                                                   |
| `WEB_PASSWORD`  | optional, aktiviert HTTP Basic Auth für die Seite                               |
| `WEB_USERNAME`  | Benutzer für Basic Auth, Standard `admin`                                       |

Die MQTT-Zugangsdaten werden als `config.json` an den Browser ausgeliefert.
Mit `WEB_PASSWORD` ist diese Datei (wie die ganze Seite) passwortgeschützt;
das Web-Passwort liegt im Container nur als MD5-Crypt-Hash vor.

Das Image wird bei jedem Push auf `main` von GitHub Actions gebaut und unter
`ghcr.io/andreas-strg/loxmqttviewer:latest` veröffentlicht (amd64, arm64, armv7).
Aktualisieren mit `docker compose pull && docker compose up -d`.
Wer lieber selbst baut, ersetzt `image:` durch `build: .`.

Das Image (busybox, ca. 4 MB, < 1 MB RAM) liefert nur die fertige `LoxMqttViewer.html` aus.
Im Docker-Build wird nichts kompiliert, der Build dauert Sekunden.
**Nach Code-Änderungen deshalb zuerst `./build-standalone.ps1` ausführen und die
neue `LoxMqttViewer.html` committen**, sonst enthält das Image die alte Version.

## Variante 2: Einzelne HTML-Datei (Doppelklick)

`LoxMqttViewer.html` öffnen, unter „⚙ Verbindungseinstellungen“
Broker-URL, Benutzer und Passwort eintragen. Die Einstellungen werden im Browser
(localStorage) gespeichert.

## Entwicklung

```
rustup target add wasm32-unknown-unknown
cargo test                          # Unit-Tests (MQTT-Codec, JSON-Aufbereitung, Baum)
cargo clippy --all-targets --all-features
trunk build --release               # Ergebnis in dist/
./build-standalone.ps1              # erzeugt LoxMqttViewer.html neu
```

Unter Windows mit dem GNU-Toolchain wird zusätzlich ein vollständiges MinGW im `PATH` benötigt
(z. B. `winget install BrechtSanders.WinLibs.POSIX.UCRT`).

Für lokale Tests mit `dist/` eine `dist/config.json` anlegen:
`{"url":"ws://192.168.178.25:9001/mqtt","username":"...","password":"..."}`
