# Look after a community

## Invite people

The server's menu → **Invite people**. Choose how long the link works and how often it can be used. Moderators see and revoke every invite under **Moderation → Invites**. The owner decides whether all members may invite.

![The invite dialog](images/invite.png)

## Roles

| | Can |
|---|---|
| **Owner** | everything below; name and picture of the server, guest mode, who may invite, appoint admins, hand the server over |
| **Admin** | make and change channels and groups, switch games on or off, decide who may do what in a channel, appoint moderators. Sees every channel, but no direct messages of others |
| **Moderator** | make guests members, time out, kick and ban, mute in voice, delete messages, sort files, read the audit log |
| **Member** | someone who was vouched for |
| **Guest** | whoever joined and was not vouched for yet |

Whoever acts on a person by their role can only act on someone below them. Right-click a person to change their role or to moderate them.

![The menu of a person](images/person-menu.png)

## Guest mode

Everyone who joins is a guest until a moderator makes them a member. With
guest mode on, a guest sees only the channels opened to guests (**Visible
to: everyone, guests included** in a channel's settings), and in them only
what was written since they joined. A new server starts with it on and with
such a channel, "Lobby", in which guests can talk and write.

A server from before guest mode keeps it off until its owner switches it on
in the server settings. Until now nobody had to be made a member, so
everyone who never was would become a guest, however long they have been
there. The switch therefore offers to make everyone there a member first:
leave that ticked, unless you want to go through the list yourself. It also
offers to make the lobby; without a channel open to guests, a guest sees
none at all. Channels without a list of their own are for members and up
from then on.

## Private channels

In a channel's settings, **Visible to** says who sees it. Lists for writing, reacting, attaching, speaking and sharing say who may do what there: everyone, or exactly the people, groups and roles on the list. **Groups** are named sets of members for these lists. They give nobody any power.

## Moderate

- **Time out:** they can still read, but not write, speak or share until it ends.
- **Kick:** they stop being a member and need an invite to come back (not on a server started with `--open`).
- **Ban:** they cannot come back with this identity until the ban ends or is lifted. A new identity needs a new invite, so revoke the one that let them in. You can delete their recent messages with it.

Each step is signed by whoever took it and kept in the audit log, under **Moderation**.

## Server settings

![The server settings](images/server-settings.png)

<sub>The server in the picture has guest mode off and games on.</sub>

**Games** and **cases** are off on a new server. Opening a case is a game of chance; the owner decides whether the server has them.

## Bots

A bot joins with an invite and a key of its own, like a person. An admin marks it as a bot in its menu, and everyone then sees a robot. How to write one: [Bots](https://github.com/Hjiaky/schatter/blob/main/docs/ARCHITECTURE.md#bots).
