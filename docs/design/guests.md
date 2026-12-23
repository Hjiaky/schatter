# Design: guests

Status: stage 1 approved by the operator 2026-12-23; stage 2 is planned. What holds today is in
[ARCHITECTURE.md](../ARCHITECTURE.md) ("Who may see what", "Roles", "Known gaps"); this file says
what was decided and why.

## 1. Intent

Whoever comes through an invite is a *guest* (role `member`) until a moderator makes them a
*Mitglied* (role `regular`). Without guest mode that is a word in the member list: a guest sees and
may do what a member does, except earn cases. An invite is a link, and links travel. So the server
gets a mode in which joining shows little, and being vouched for shows the rest.

"Guest" below means: role `member`, on a server whose guest mode is on. With the mode off, nothing
changes for anyone.

## 2. What a guest sees

| | Mode off | Mode on, stage 1 | Stage 2 |
|---|---|---|---|
| Channels, names, topics | every channel without a list | only those opened to guests | |
| Messages | the whole history | from their joining on | |
| Files | all in the channels they see | only those in messages they may see | |
| Who is in which voice channel | every channel they see | the channels opened to guests | |
| Member list | everyone, with role, groups, online | the same | themselves, moderators and above, and who writes or talks where guests are |
| Joining date, last activity, devices of others | on request | refused | |
| Groups (names, colours) | all | their own | |
| Sounds of the server | those for their role | none | |
| Name and picture of the server | yes | yes (public without a login) | |
| Audit log, bans | no | no | |

## 3. What a guest may do

| | Mode off | Mode on |
|---|---|---|
| Write, react, talk, listen | as the lists say | the same, in the channels opened to guests |
| Watch a screen | yes | yes, there |
| Share a screen | as the lists say | no |
| Attach files | as the lists say | no, not in ephemeral messages or conversations either |
| Set a picture or a card | yes | no (removing one is allowed) |
| Start a conversation, poke | anyone who takes it | only within a conversation that exists already |
| Make invites | if members may | no |
| Sit at a table (games) | yes | no |
| Change their name, leave | yes | yes |

What is "no" here is no whatever a channel's list says. When a moderator makes them a member, all of
it falls away at once, older messages included. Private channels stay private.

## 4. Who sees a channel

Four choices in a channel's settings and when one is made, all of them the access list for `view`
there always was:

| Choice | List |
|---|---|
| Everyone, guests included | `r:member` |
| Members and up | `r:regular` |
| Moderators and up | `r:mod` |
| Certain people or groups | `u:…`, `g:…` |

- **Closed unless opened.** With the mode on, a channel without a list of its own is for members and
  up. A guest gets in only where the channel's *own* list names them; the server's default list
  never lets a guest in. Forgetting a setting must not open a channel.
- A channel a guest may not see is not there for them: no name, no lock.
- Channels open to guests are marked for everyone else, so that people know who may be reading.

## 5. The lobby

A place for guests to be: an ordinary voice channel whose list is `r:member`. One channel is enough,
since a voice channel can be written in. It is offered when the mode is switched on, and a new server
has one. Nothing about it is special: it can be renamed, closed or deleted, and there can be more of
them, a channel with rules that only moderators write in, for example. A client shows a guest the lobby
on arriving and never joins its voice for them. Where there is no such channel, it says that a
moderator has to let them in.

## 6. Decisions

- **Guests may write and talk in the lobby.** Otherwise they cannot say who they are.
- **No pictures.** An avatar and a card are uploads, and are shown to everyone.
- **A mode, and not only better default lists.** Lists could keep guests out of channels; they
  cannot cut off history, conversations, invites or pictures.
- **History starts at joining, by `seq`.** `users.join_seq` is the newest message there was when
  they were let in, by the server's order and not by anyone's clock. Leaving and coming back sets it
  anew. It also decides about what is said later of an older message: an edit carries the new text,
  so a guest is not sent it. Conversations are left out of this, they are the guest's own.
- **On for new servers, off for old ones.** On a server from before, whoever was never made a
  member would find themselves a guest, people who have been there for years among them. So the
  owner switches it on, and is offered to make everyone there a member in the same step.
- **The owner's switch.** It changes what everyone below may see at once. Switching, promoting and
  the lobby are one signed action (`guests`) and one transaction.
- **An invite stands for its maker.** One a guest made while members could invite lets nobody in
  as long as its maker is a guest.

## 7. Stage 2: a shorter member list

Planned: a guest is told only of themselves, moderators and above, and whoever writes or talks in the
channels they see. It is a stage of its own because `ready` lists the members once for all, and
every change of a member (coming, going, a name, a picture) goes to everyone. For guests both have to
be told per reader, and `members_get` has to refuse who is not theirs to know. Until then a guest
sees the whole member list (Known gaps 32).
