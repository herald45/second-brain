# Running sb on a home server

Develop on your computer; let an always-on machine own the brain (database, vault,
Google tokens, journal repository) and serve every client:

| Client | Runs on the server | Reached through |
|---|---|---|
| API clients (phone app, scripts) | `sb web` (same API as `sb serve`) | HTTPS on your private network |
| Web UI | `sb web` | the same address, `#token=<SB_API_TOKEN>` |
| Terminal dashboard | nothing extra | `ssh -t <server> sb dash` |
| Journal sync, Google sync, briefing | `sb daemon` | git remote shared with the phone |

`sb web` runs beside the daemon (mutations share the operation lock), so one port
serves both the browser and API clients. With `autonomy.daemon_llm = false` the
daemon never calls the model; analysis then runs only when a client asks for it.

## Setup

1. On the server: a C toolchain, `rsync` and [rustup](https://rustup.rs).
2. From your computer: `scripts/deploy-server.sh <ssh-host>` builds the current
   commit on the server and installs `sb` (rerun it to upgrade).
3. Copy `~/second-brain` to the server once (stop the local daemon first), give the
   server write access to the journal remote (a deploy key), then check `sb sync`.
4. Token: `echo "SB_API_TOKEN=$(openssl rand -hex 32)" > ~/.config/second-brain/server.env`
   and `chmod 600` it. Hex keeps it usable in the web URL.
5. Install `examples/second-brain.service` and `examples/second-brain-web.service`
   as user units, set the `--allowed-origin` to your HTTPS address, run
   `loginctl enable-linger` once (as root) so they start at boot, and enable both.
6. HTTPS, private only: `tailscale serve --bg 7878` (after
   `sudo tailscale set --operator=$USER`). Never expose the port publicly: the token
   is the only lock.
7. In a browser: `https://<server>/#token=<token>`. API clients send the same token
   as `Authorization: Bearer <token>`.
