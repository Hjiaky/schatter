# Privacy and security

## Who can read what

| | On the way | Whoever runs the server |
|---|---|---|
| Channels | encrypted | can read them: they are stored as plain text |
| Direct messages | encrypted | cannot read them. Sees who writes to whom, when and roughly how much |
| Voice, screens, cameras | encrypted | could listen in and watch |
| Ephemeral messages in a channel | encrypted | passes them on readable, stores nothing |
| Ephemeral messages between two people | encrypted | cannot read them |

"On the way" assumes [HTTPS](Run-a-server.md#https). Encrypted channels and calls are [planned](https://github.com/Hjiaky/schatter/blob/main/docs/ARCHITECTURE.md#roadmap).

**Every message is signed** by its author, so a server cannot put words into anyone's mouth. It can hold messages back.

## What direct messages do not protect

- There is no forward secrecy: whoever gets hold of one of the two identities can read everything written before as well.
- In a browser the program itself comes from the server. Against the person who runs it, the [apps](Apps.md) protect better.
- If one side's Schatter is too old, the conversation says that it is not encrypted.

To be sure that the other one is who they say, compare the identity key on their card over another way, such as the phone.

## Who else is involved

Nothing phones home: no telemetry, no external fonts, no push service, no relay for voice run by someone else. With `--domain` the server gets its certificate from Let's Encrypt, which learns the domain and never sees what is said. You can use a certificate of your own.

Every server you add sees your network address, and your name, picture and key.

## Report a hole

In private, please: [SECURITY](https://github.com/Hjiaky/schatter/blob/main/SECURITY.md). What is known and left open is listed under "Known gaps" in the [architecture document](https://github.com/Hjiaky/schatter/blob/main/docs/ARCHITECTURE.md#abuse-resistance).
