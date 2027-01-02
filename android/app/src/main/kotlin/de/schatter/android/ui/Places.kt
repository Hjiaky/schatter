package de.schatter.android.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import de.schatter.android.ui.cards.CollectionPage
import de.schatter.android.ui.cards.GiftCasesSheet
import de.schatter.android.ui.chat.AttachSheet
import de.schatter.android.ui.chat.EmojiSheet
import de.schatter.android.ui.chat.EphemeralPicturePage
import de.schatter.android.ui.chat.EphemeralSheet
import de.schatter.android.ui.chat.MessageMenuSheet
import de.schatter.android.ui.chat.ReactSheet
import de.schatter.android.ui.chat.ReactionsSheet
import de.schatter.android.ui.chat.TopicSheet
import de.schatter.android.ui.files.FilesPage
import de.schatter.android.ui.files.PicturePage
import de.schatter.android.ui.files.SendToSheet
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Sheet
import de.schatter.android.ui.parts.SheetBody
import de.schatter.android.ui.people.PersonSheet
import de.schatter.android.ui.people.PokeSheet
import de.schatter.android.ui.server.ChannelSettingsPage
import de.schatter.android.ui.server.GroupsPage
import de.schatter.android.ui.server.InvitesPage
import de.schatter.android.ui.server.ModerationPage
import de.schatter.android.ui.server.ReadersPage
import de.schatter.android.ui.server.ServerSettingsPage
import de.schatter.android.ui.setup.ExportIdentitySheet
import de.schatter.android.ui.setup.UnlockIdentitySheet
import de.schatter.android.ui.settings.InboxPage
import de.schatter.android.ui.settings.NotificationsSheet
import de.schatter.android.ui.settings.NotifySheet
import de.schatter.android.ui.settings.SettingsPage
import de.schatter.android.ui.settings.WhileAwaySheet
import de.schatter.android.ui.setup.AddServerSheet
import de.schatter.android.ui.shell.ChannelMenuSheet
import de.schatter.android.ui.shell.DmMenuSheet
import de.schatter.android.ui.shell.NewDmSheet
import de.schatter.android.ui.shell.ServerMenuSheet
import de.schatter.android.ui.shell.UserMenuSheet
import de.schatter.android.ui.theme.S3
import de.schatter.android.ui.theme.look
import de.schatter.android.ui.voice.CallPage
import de.schatter.android.ui.voice.RoutesSheet
import de.schatter.android.ui.voice.ScreenPage
import de.schatter.android.ui.voice.SoundboardSheet

/** What a sheet is drawn by. Each closes itself with `app.nav.down()`. */
@Composable
fun BoxScope.SheetOf(place: Place) = when (place) {
    is Place.AddServer -> AddServerSheet()
    is Place.ServerMenu -> ServerMenuSheet(place.server)
    is Place.UserMenu -> UserMenuSheet()
    is Place.ChannelMenu -> ChannelMenuSheet(place.server, place.channel)
    is Place.NewDm -> NewDmSheet()
    is Place.DmMenu -> DmMenuSheet(place.server, place.channel)
    is Place.Topic -> TopicSheet(place.server, place.channel)
    is Place.MessageMenu -> MessageMenuSheet(place.server, place.message)
    is Place.React -> ReactSheet(place.server, place.message)
    is Place.Reactions -> ReactionsSheet(place.server, place.message)
    is Place.Attach -> AttachSheet(place.server, place.channel)
    is Place.Ephemeral -> EphemeralSheet(place.server, place.channel)
    is Place.Emoji -> EmojiSheet(place.pick, place.search)
    is Place.Person -> PersonSheet(place.server, place.user)
    is Place.Poke -> PokeSheet(place.server, place.user)
    is Place.Notifications -> NotificationsSheet(place.server, place.channel)
    is Place.Soundboard -> SoundboardSheet(place.server)
    is Place.SendTo -> SendToSheet(place.files)
    is Place.Notify -> NotifySheet()
    is Place.WhileAway -> WhileAwaySheet()
    is Place.Routes -> RoutesSheet()
    is Place.GiftCases -> GiftCasesSheet(place.server, place.user)
    is Place.ExportIdentity -> ExportIdentitySheet(place.own, place.run)
    is Place.UnlockIdentity -> UnlockIdentitySheet(place.file, place.run)
    is Place.Confirm -> ConfirmSheet(place)
    else -> error("$place is a page")
}

/** What a page is drawn by. Back closes it, `app.nav.back()` too. */
@Composable
fun Page(place: Place) = when (place) {
    is Place.ChannelSettings -> ChannelSettingsPage(place.server, place.channel, place.kind)
    is Place.Readers -> ReadersPage(place.server, place.channel)
    is Place.ServerSettings -> ServerSettingsPage(place.server)
    is Place.Invites -> InvitesPage(place.server)
    is Place.Groups -> GroupsPage(place.server)
    is Place.Moderation -> ModerationPage(place.server, place.user, place.action)
    is Place.Files -> FilesPage(place.server, place.channel)
    is Place.Picture -> PicturePage(place.server, place.message, place.file)
    is Place.EphemeralPicture -> EphemeralPicturePage(place.server, place.message, place.file)
    is Place.Screen -> ScreenPage(place.user)
    is Place.Call -> CallPage()
    is Place.Collection -> CollectionPage(place.server)
    is Place.Settings -> SettingsPage(place.tab)
    is Place.Inbox -> InboxPage()
    else -> error("$place is a sheet")
}

@Composable
private fun BoxScope.ConfirmSheet(ask: Place.Confirm) {
    val nav = app.nav
    Sheet(nav::down, ask.title) {
        SheetBody {
            Say(ask.body, color = look.text2)
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(S3)) {
                Button(t("common.cancel"), nav::down, Modifier.weight(1f))
                Button(ask.action, { nav.down(); ask.run() }, Modifier.weight(1f), if (ask.danger) Kind.DANGER else Kind.PRIMARY)
            }
        }
    }
}
