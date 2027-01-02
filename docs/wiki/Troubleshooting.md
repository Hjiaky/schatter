# Troubleshooting

## Text works, voice does not

Voice goes over **UDP**, on the same port number as the page.

- Is the port open for UDP as well, in the firewall and at the router?
- Behind NAT or in Docker the server has to be told its public address: `--voice-ip` or `SCHATTER_VOICE_IP`.
- A reverse proxy does not carry voice. Open the UDP port of the server itself.
- If it fails for one person only, their network may block UDP. Try another one.

## "Voice needs a secure connection"

Browsers give the microphone only to pages over HTTPS, or on `localhost`. See [HTTPS](Run-a-server.md#https).

## "The identity of this server has changed"

The server was set up anew with an empty data directory, or someone is pretending to be it. Ask whoever runs it before you trust the new identity. Whoever moves a server takes the whole [data directory](Run-a-server.md#back-up-and-restore) along, and this does not appear.

## "No certificate authority vouches for …"

The server uses a certificate of its own. Ask whoever runs it for the server's id, which is in its log at each start, and compare. Go on only if it is the same: if it is another one, someone is in between.

## "This server is invite-only"

You need an invite link. If you were a member before, you are probably here with another identity: import the file of the old one under Settings → Profile.

## I see only one channel, or none

You are a guest. A moderator has to make you a member.

## The server does not start

It says why in its log. Two that protect your data:

- **Another server runs on the same data directory.** One directory belongs to one server.
- **An empty database lies beside stored files.** Usually half a back-up was put back. Put the whole directory back.

## The link to claim the server no longer works

It works for a day. Start the server again and it prints a new one. Is there an owner already who lost their key, see [here](Run-a-server.md#the-owner-lost-their-key).

## Something else

[Open an issue](https://github.com/Hjiaky/schatter/issues) with what you did, what happened, and the version from Settings → About. A security hole is reported [in private](Privacy-and-security.md#report-a-hole).
