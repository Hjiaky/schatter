# Configuration

Every setting is a flag or an environment variable, read when the server starts. What belongs to the community (its name, guest mode, who may invite) is set by the owner [in the app](Look-after-a-community.md).

| Flag | Environment | Default | |
|---|---|---|---|
| `--listen` | `SCHATTER_LISTEN` | `0.0.0.0:4747`, or `:443` with HTTPS | HTTP(S) and WebSocket address |
| `--domain` | `SCHATTER_DOMAIN` | | Domain name, or several with commas between them; turns on HTTPS with an automatic certificate. People can log in through each |
| `--acme-email` | `SCHATTER_ACME_EMAIL` | | Contact address given to the certificate authority |
| `--acme-staging` | `SCHATTER_ACME_STAGING` | off | Use Let's Encrypt's test environment |
| `--tls-self-signed` | `SCHATTER_TLS_SELF_SIGNED` | off | HTTPS with a generated certificate that the server's own key vouches for (the apps take it, browsers warn) |
| `--tls-cert`, `--tls-key` | `SCHATTER_TLS_CERT`, `SCHATTER_TLS_KEY` | | HTTPS with your own certificate (PEM) |
| `--data-dir` | `SCHATTER_DATA` | `data` | Where the database and certificates live |
| `--name` | `SCHATTER_NAME` | `Schatter` | Server name on first start |
| `--guest-mode` | `SCHATTER_GUEST_MODE` | `on` | Whether a new server starts with [guest mode](Look-after-a-community.md#guest-mode) and a lobby (`on` or `off`). Read on first start only |
| `--public-url` | `SCHATTER_PUBLIC_URL` | derived from the first `--domain` | Public base URL, e.g. `https://chat.example.org` |
| `--voice-port` | `SCHATTER_VOICE_PORT` | same as the HTTP(S) port | UDP port for voice |
| `--voice-ip` | `SCHATTER_VOICE_IP` | all local IPv4 addresses | Address(es) clients reach voice on; set to your public IP behind NAT |
| `--open` | `SCHATTER_OPEN` | off | Let anyone join without an invite |
| `--max-connections` | `SCHATTER_MAX_CONNECTIONS` | `4096` | Most simultaneous connections |
| `--max-connections-per-ip` | `SCHATTER_MAX_CONNECTIONS_PER_IP` | `64`; unlimited behind a proxy | Most simultaneous connections from one address (`0` = no limit) |
| `--max-connects-per-minute` | `SCHATTER_MAX_CONNECTS_PER_MINUTE` | `120` | Most new connections one address may open per minute (`0` = no limit). An IPv6 address counts as its /64 network. Behind a proxy only with `--trust-proxy`, and then for logins |
| `--max-joins-per-hour` | `SCHATTER_MAX_JOINS_PER_HOUR` | `30` | On an `--open` server: most new people admitted per hour (and three per address) |
| `--reset-owner` | | | Print a new claim link and exit, for a server whose owner lost their key. The previous owner becomes an admin |
| `--trust-proxy` | `SCHATTER_TRUST_PROXY` | off | Behind a reverse proxy that sets `X-Forwarded-For`: take client addresses from it, which brings the per-address limit back. Never without such a proxy: the header is then whatever the client sends |
| `--screen-max-mbit` | `SCHATTER_SCREEN_MAX_MBIT` | `20` | Highest bitrate accepted for one screen share |
| `--camera-max-mbit` | `SCHATTER_CAMERA_MAX_MBIT` | `2.5` | Highest bitrate accepted for one camera |
| `--max-video-publishers` | `SCHATTER_MAX_VIDEO_PUBLISHERS` | `16` | Most screens and cameras shown at once in one voice channel, together |
| `--max-upload-mb` | `SCHATTER_MAX_UPLOAD_MB` | `25` | Largest file one upload may carry |
| `--upload-daily-mb` | `SCHATTER_UPLOAD_DAILY_MB` | `500` | Most one member may start uploading per day (UTC) |
| `--storage-quota-gb` | `SCHATTER_STORAGE_QUOTA_GB` | `5` | Room for all uploaded files together |
| `--storage-member-mb` | `SCHATTER_STORAGE_MEMBER_MB` | a tenth of `--storage-quota-gb`, at least `--max-upload-mb` | Room for the files of one member: what they uploaded and attached, and what they are uploading (`0` = no share, so one member can fill the room for everyone) |
| `--no-uploads` | `SCHATTER_NO_UPLOADS` | off | Refuse all file uploads |
| `--no-tables` | `SCHATTER_NO_TABLES` | off | Keep tables (the games) off whatever the server's setting says; nobody can switch them on while it is given |
| `--text-daily-kb` | `SCHATTER_TEXT_DAILY_KB` | `5000` | Most text one member may write per day (UTC), in kB: messages and edits (`0` = no limit) |
| `--max-bans` | `SCHATTER_MAX_BANS` | `10000` | Most bans in force at one time (`0` = no limit) |

The limits among these are set where the server is started and nowhere
else: nothing in the app shows or changes them, and no role can.
