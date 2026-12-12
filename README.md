# loxMqttViewer

[Deutsch](README.de.md) | **English**

![LoxMqttViewer](screenshot.jpg)

MQTT viewer optimized for use with [loxMqttRelay](https://github.com/Jakob-Gliwa/loxMqttRelay) or **[Loxberry](https://github.com/LoxBerry-Project/Loxberry)**

- Web interface written in Rust ([Leptos](https://leptos.dev), runs as WebAssembly in the browser).
- The browser connects directly to the broker via **MQTT over WebSocket**; there is no backend.
- The special syntax required for Loxone inputs is taken into account; JSON messages are split into their fields.
- Search filter as regex (case-insensitive) across topic, value and original message.
- "Baumansicht" (tree view) switch: topics are grouped hierarchically by their `/` levels; levels can be expanded and collapsed with a click.
- At most 500 rows are displayed; the filter searches all messages.
- The switches (Loxone syntax, sort by date, tree view) are stored in the browser and in the URL (`#lox=1&datum=1&baum=0`).

The user interface is in German.

## Option 1: Docker Compose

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

The page is then available at `http://<host>:4567`.
Alternatively, use the `compose.yaml` from the repository and put the values into a `.env` file (template: `.env.example`).

| Variable        | Meaning                                                                         |
| --------------- | ------------------------------------------------------------------------------- |
| `MQTT_URL`      | e.g. `ws://192.168.178.25:9001/mqtt`, empty = `ws://<host of the page>:9001/mqtt` |
| `MQTT_USERNAME` | MQTT user                                                                       |
| `MQTT_PASSWORD` | MQTT password                                                                   |
| `WEB_PASSWORD`  | optional, enables HTTP basic auth for the page                                  |
| `WEB_USERNAME`  | user for basic auth, default `admin`                                            |

The MQTT credentials are delivered to the browser as `config.json`.
With `WEB_PASSWORD` set, this file (like the whole page) is password-protected;
inside the container the web password is only stored as an MD5-crypt hash.

The image is built by GitHub Actions on every push to `main` and published as
`ghcr.io/andreas-strg/loxmqttviewer:latest` (amd64, arm64, armv7).
Update with `docker compose pull && docker compose up -d`.
To build it yourself, replace `image:` with `build: .`.

The image (busybox, about 4 MB, < 1 MB RAM) only serves the prebuilt `LoxMqttViewer.html`.
Nothing is compiled during the Docker build, so it takes seconds.
**After code changes, run `./build-standalone.ps1` first and commit the new
`LoxMqttViewer.html`**, otherwise the image will contain the old version.

## Option 2: Single HTML file (double-click)

Open `LoxMqttViewer.html`, then enter the broker URL, user and password under
"⚙ Verbindungseinstellungen" (connection settings). The settings are stored in the
browser (localStorage).

## Development

```
rustup target add wasm32-unknown-unknown
cargo test                          # unit tests (MQTT codec, JSON processing, tree)
cargo clippy --all-targets --all-features
trunk build --release               # output in dist/
./build-standalone.ps1              # regenerates LoxMqttViewer.html
```

On Windows with the GNU toolchain, a complete MinGW in `PATH` is also required
(e.g. `winget install BrechtSanders.WinLibs.POSIX.UCRT`).

For local testing with `dist/`, create a `dist/config.json`:
`{"url":"ws://192.168.178.25:9001/mqtt","username":"...","password":"..."}`
