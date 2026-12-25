package de.schatter.android.ui.server

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import de.schatter.android.core.Group
import de.schatter.android.core.Server
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.cleanName
import de.schatter.android.ui.nameError
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Field
import de.schatter.android.ui.parts.Heading
import de.schatter.android.ui.parts.Hint
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Label
import de.schatter.android.ui.parts.Line
import de.schatter.android.ui.parts.PageFrame
import de.schatter.android.ui.parts.PageList
import de.schatter.android.ui.parts.Section
import de.schatter.android.ui.parts.Tick
import de.schatter.android.ui.parts.Wrong
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.said
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import de.schatter.android.ui.tn
import kotlinx.coroutines.launch
import kotlinx.serialization.json.put

private const val NEW = ""

/** The groups of a server; one of them, or a new one, is a page inside (`Dialogs.svelte` → groups). */
@Composable
fun GroupsPage(server: String) {
    val s = serverFor(Place.Groups(server), server) { it.canManage && it.has("acl") } ?: return
    val app = app
    var open by rememberSaveable { mutableStateOf<String?>(null) }
    val back = { open = null }
    if (open == NEW) return NewGroup(s, back)
    s.groups.firstOrNull { it.id == open }?.let { return OneGroup(s, it, back) }

    PageFrame(t("dialogs.groups.title"), foot = { Button(t("dialogs.groups.newPlaceholder"), { open = NEW }, Modifier.fillMaxWidth(), Kind.PRIMARY, s.ready, "plus") }) {
        Section(null, hint = t("android.groups.lead")) {
            if (s.groups.isEmpty()) Hint(t("dialogs.groups.empty"))
            val sizes = remember(s.members) { s.members.values.filter { !it.gone }.flatMap { it.groups }.groupingBy { it }.eachCount() }
            Column {
                for (g in s.groups) Line(g.name, { open = g.id }, tn("dialogs.groups.members", sizes[g.id] ?: 0), lead = { Box(Modifier.size(20.dp), Alignment.Center) { Swatch(g) } })
            }
        }
        Section(null) { Line(t("dialogs.accessDefaults"), { app.nav.to(Place.ChannelSettings(server, "")) }, lead = { Icon("lock") }) }
    }
}

/** What a group is offered to be coloured in, each with its name; any other can be written. */
val GroupColours = listOf(
    "#5b8c5a" to "android.colour.green", "#3f8f8a" to "android.colour.teal", "#4a7fb5" to "android.colour.blue", "#6a6fc4" to "android.colour.indigo",
    "#8f63b8" to "android.colour.violet", "#b85c94" to "android.colour.pink", "#c0504d" to "android.colour.red", "#c9773a" to "android.colour.orange",
    "#b8963e" to "android.colour.yellow", "#7d7f82" to "android.colour.grey",
)

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Colours(value: String, onChange: (String) -> Unit) = Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(S2)) {
    Label(t("dialogs.groups.colour"))
    FlowRow(Modifier.fillMaxWidth(), Arrangement.spacedBy(S1), Arrangement.spacedBy(S1)) {
        for ((hex, name) in GroupColours) {
            val on = hex.equals(value, ignoreCase = true)
            val colour = colourOf(hex) ?: continue
            Box(
                Modifier.size(Touch).press({ onChange(hex) }, radius = Touch / 2, label = t(name), role = Role.RadioButton).semantics { selected = on },
                Alignment.Center,
            ) { Box(Modifier.size(32.dp).clip(CircleShape).background(colour), Alignment.Center) { if (on) Icon("check", size = 18.dp, color = Color.White) } }
        }
    }
    Field(value, { onChange(it.trim().take(7)) }, label = t("android.groups.hex"), placeholder = "#5b8c5a", keyboard = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Ascii), style = Mono)
}

@Composable
private fun NewGroup(server: Server, onBack: () -> Unit) {
    val core = app.core
    val asking = rememberAsking()
    var name by rememberSaveable { mutableStateOf("") }
    var colour by rememberSaveable { mutableStateOf(GroupColours[0].first) }
    val next = cleanName(name)
    val wrong = if (next.isEmpty()) null else nameError(next, server.nameLimit)
    PageFrame(
        t("dialogs.groups.newPlaceholder"), onBack,
        foot = {
            Refused(asking)
            Button(
                t("common.create"), { asking.run(onBack) { core.act(server.address, "group_create") { put("name", next); put("color", colour.lowercase()) } } },
                Modifier.fillMaxWidth(), Kind.PRIMARY, server.ready && !asking.busy && next.isNotEmpty() && wrong == null && colourOf(colour) != null,
            )
        },
    ) {
        Section(null) {
            Field(name, { name = it.take(256) }, label = t("common.name"))
            wrong?.let { Wrong(it) }
        }
        Colours(colour) { colour = it }
    }
}

@Composable
private fun OneGroup(server: Server, group: Group, onBack: () -> Unit) {
    val app = app
    val core = app.core
    val scope = rememberCoroutineScope()
    val saving = rememberAsking()
    val deleting = rememberAsking()
    var name by rememberSaveable(group.name) { mutableStateOf(group.name) }
    var colour by rememberSaveable(group.color) { mutableStateOf(group.color.orEmpty()) }
    var query by rememberSaveable { mutableStateOf("") }
    /** Who was ticked or unticked, until the server has said so too. */
    val asked = remember { mutableStateMapOf<String, Boolean>() }
    var refused by remember { mutableStateOf<String?>(null) }
    val nextName = cleanName(name).takeIf { it.isNotEmpty() && it != group.name }
    val nextColour = colour.lowercase().takeIf { it.isNotEmpty() && it != group.color?.lowercase() }
    val wrong = nextName?.let { nameError(it, server.nameLimit) }
    val before = remember(group.id) { server.members.values.filter { group.id in it.groups }.map { it.id }.toSet() }
    val people = remember(server.members, query) { peopleFor(server, query, before) }

    fun tick(user: String, on: Boolean) {
        if (user in asked) return
        asked[user] = on
        refused = null
        scope.launch {
            val said = core.act(server.address, "group_member") { put("group", group.id); put("user", user); put("on", on) }
            if (said != null) refused = said.ifEmpty { "core.conn.noResponse" }
            asked.remove(user)
        }
    }

    PageList(t("dialogs.acl.group", "name" to group.name), onBack) {
        item("form") {
            Column(Modifier.fillMaxWidth().padding(bottom = S5), Arrangement.spacedBy(S4)) {
                Field(name, { name = it.take(256) }, label = t("common.name"))
                wrong?.let { Wrong(it) }
                Colours(colour) { colour = it }
                Refused(saving)
                Button(
                    t("common.save"),
                    {
                        saving.run {
                            core.act(server.address, "group_update") {
                                put("id", group.id)
                                if (nextName != null) put("name", nextName)
                                if (nextColour != null) put("color", nextColour)
                            }
                        }
                    },
                    Modifier.fillMaxWidth(), Kind.PRIMARY,
                    server.ready && !saving.busy && wrong == null && (nextName != null || nextColour != null) && (nextColour == null || colourOf(nextColour) != null),
                )
            }
        }
        item("members") {
            Column(Modifier.fillMaxWidth().padding(bottom = S2), Arrangement.spacedBy(S2)) {
                Heading(t("dialogs.sound.members"))
                Field(query, { query = it.take(64) }, placeholder = t("sidebar.dm.search"))
                refused?.let { Wrong(said(it)) }
                if (people.isEmpty()) Hint(t("android.access.none"))
            }
        }
        items(people.size, { "u:" + people[it].id }) { n ->
            val m = people[n]
            val on = asked[m.id] ?: (group.id in m.groups)
            Tick(m.name, on, { tick(m.id, !on) }, enabled = server.ready, lead = { Avatar(server, m.id, 32.dp) })
        }
        item("delete") {
            Column(Modifier.fillMaxWidth().padding(top = S5), Arrangement.spacedBy(S2)) {
                Refused(deleting)
                Button(
                    t("sidebar.channel.delete", "name" to group.name),
                    {
                        app.nav.up(Place.Confirm(t("sidebar.confirm.deleteTitle", "name" to group.name), t("android.groups.deleteBody"), t("common.delete")) {
                            deleting.run { core.act(server.address, "group_delete") { put("id", group.id) } }
                        })
                    },
                    Modifier.fillMaxWidth(), Kind.DANGER, server.ready && !deleting.busy, "trash",
                )
            }
        }
    }
}
