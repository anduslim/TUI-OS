# TUI OS v2 (Rust)

The v2 rearchitecture: the Olares One does the work, the Boox only draws.

```
Boox app (Kotlin shell + Rust core)            Olares One
  keys, taps, swipes  ───────────────▶  tuiosd ── PTYs ── Shell / Agent / K9s tabs
  cell-grid frames    ◀───────────────    alacritty_terminal emulates each tab,
   TLS WebSocket (postcard), port 7420     sends only the rows that changed
```

| Crate | What it is |
|-------|------------|
| `crates/tuios-proto` | Messages, the cell grid + row diff, and the login/pairing helpers shared by both sides |
| `crates/tuiosd` | Server: tabs (one PTY each), the tab bar, TLS, device pairing, key encoding for each program's terminal modes |
| `crates/tuios-client` | Client core: pinned-TLS connection with login and reconnect, grid model, software renderer (JetBrains Mono, six-colour E-ink palette) |
| `crates/tuios-desktop` | `tuios`, the laptop client (winit + softbuffer) |
| `crates/tuios-android` | JNI core of the Boox app; draws into the SurfaceView's buffer and posts only the dirty rectangle |
| `android/` | Gradle project: `MainActivity` (keys, pairing, lock), `DeviceKey` (Keystore key + fingerprint), `TermView` (surface, touch) |

## How login works

* **Pairing, once per device.** `tuiosd pair` on the Olares prints an 8-digit code and a link. The device makes an EC P-256 key (on the Boox inside the Android Keystore, released only by a fingerprint touch; on the laptop a 0600 file) and sends its public half with proof of the code. The link also carries the server certificate's SHA-256, which the device pins.
* **Every open or wake.** The server sends a random challenge; the Boox asks for your fingerprint, the Keystore signs the challenge (bound to the pinned certificate), and tuiosd checks it against the paired key. No password or token is ever typed.
* **Screen off** disconnects and forgets the session. While the screen stays on, a short-lived token lets the app reconnect after a Wi-Fi drop without asking again.
* **Lost device:** `tuiosd devices revoke boox`. It is disconnected within 5 seconds.

If the Boox's fingerprint sensor isn't Class 3, the prompt (fingerprint or screen-lock PIN) gates the key instead; Settings shows which mode the key uses.

## Set up the server on the Olares One

```bash
# 1. Binary (from the GitHub Release or the "tuiosd" CI artifact)
sudo install -m 755 tuiosd-x86_64-linux /usr/local/bin/tuiosd

# 2. Config (tabs, address). Edit the Agent tab's command if yours differs.
mkdir -p ~/.config/tuiosd
tuiosd --print-config > ~/.config/tuiosd/config.toml

# 3. Service (runs as user olares, restarts on failure and at boot)
sudo cp tuiosd.service /etc/systemd/system/      # rust/deploy/tuiosd.service
sudo systemctl daemon-reload && sudo systemctl enable --now tuiosd
journalctl -u tuiosd -f

# 4. Pair each device (prints a code and an adb command, waits until it pairs)
tuiosd pair
tuiosd devices
```

Allow **TCP 7420** in Olares Settings > VPN, the same way as port 9090 for the Prometheus proxy, so devices reach `100.64.0.1:7420` over the VPN.

The state lives next to the config: `tls-cert.der`/`tls-key.der` (made on first run; replacing them means pairing every device again), `devices.toml`, and `pairing.toml` while a pairing is open.

## Side panels

Ctrl+Shift+M (or tap **Metrics** at the right end of the tab bar) opens the left panel; Ctrl+Shift+A (or **Agents**) opens the right one. Each device remembers its own choice; the terminal narrows to make room.

* **Metrics** (left): CPU, RAM, GPU, VRAM, both disks, network and load from Prometheus (`[metrics]`, default `http://127.0.0.1:9090`, the socat proxy on the Olares host). Override any PromQL under `[metrics.queries]`.
* **Apple Health** (left, below the metrics): read from the snapshot file in `[health]` (`~/.local/share/tuiosd/health.json`, written every 15 minutes from Conduit's data by `~/tuiosd-health/export-health.sh`). Shows today's activity, resting HR, HRV, VO2 max, last night's sleep, a 7-day step chart and the last workout, with how long ago Conduit last synced. A missing file hides it.
* **Agents** (right): Claude Code sessions (working, idle, or **needs you** in red when it waits for a permission answer), their current tool, running subagents and open tasks. Below that, Hermes: active agents and runs, open sessions with their subagents, platforms needing attention, failed cron jobs and the next job.

Claude Code reports through hooks that run `tuiosd hook claude` (it writes one small file per session under `~/.config/tuiosd/agents/claude/`, no network):

```bash
tuiosd hook claude --print-settings     # merge the "hooks" block into ~/.claude/settings.json
```

Hermes needs the gateway address and its API key in a file:

```toml
[hermes]
url = "http://10.233.51.190:8642"       # kubectl get svc -n hermesagent-anduslim hermesgateway
key_file = "/home/olares/.config/tuiosd/hermes.key"   # API_SERVER_KEY from /opt/data/.env, chmod 600
```

## Install the Boox app

```bash
adb install -r tuios2-<version>-arm64-v8a.apk
```

Then run `tuiosd pair` on the Olares and paste the `adb shell "am start ..."` line it prints, or open the app and type the code. It installs beside v1 (`org.olares.tuios2`), signed with the same release key. Use Fast refresh mode for it in the Boox app settings, as for v1.

| Input | Does |
|-------|------|
| Keyboard cover | Everything goes to the current tab; Ctrl+B etc. reach tmux. BACK is Escape |
| Ctrl+Shift+M, Ctrl+Shift+A, or tap Metrics / Agents on the top row | Show or hide the side panels |
| Ctrl+1 … Ctrl+9, or tap a label on the top row | Switch tabs. A `!` on a label means that tab rang its bell (Claude Code waiting) |
| Ctrl+Shift+C | Copy the screen to the Android clipboard (tmux copy mode copies too) |
| Ctrl+V, Shift+Insert, long press | Paste the Android clipboard |
| Ctrl+Alt+S | Settings (font size, pair again) |
| Tap | Click (tmux/k9s with mouse mode); unlock when locked |
| Vertical swipe | Scroll back through output (mouse wheel inside tmux) |
| Two-finger tap | Show or hide the on-screen keyboard |

## Laptop client

```bash
cargo install --path crates/tuios-desktop     # or cargo run --release -p tuios-desktop --
tuios pair 'tuios2://pair?...'                # the link tuiosd pair prints
tuios                                         # --eink previews the Boox palette, --font-size 20
```

It shares the tabs with the Boox (each device picks its own current tab). Ctrl+Shift+C copies the screen, Ctrl+Shift+V pastes.

## Develop

```bash
cargo test --workspace      # includes end-to-end tests: real PTYs + TLS server + client, pairing, tabs, revoke
cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings
```

Android build (CI does this in `.github/workflows/rust.yml`):

```bash
cargo install cargo-ndk
cargo ndk -t arm64-v8a -P 30 -o android/app/src/main/jniLibs build --release -p tuios-android
gradle -p android assembleRelease
```
