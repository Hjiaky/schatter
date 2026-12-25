package de.schatter.android.ui.voice

import android.net.Uri
import android.util.Base64
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.core.Role
import de.schatter.android.core.Server
import de.schatter.android.core.Sound
import de.schatter.android.core.SoundSlots
import de.schatter.android.core.text
import de.schatter.android.platform.OwnSound
import de.schatter.android.platform.OwnSounds
import de.schatter.android.platform.Picked
import de.schatter.android.platform.pick
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Field
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Label
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Segments
import de.schatter.android.ui.parts.Sheet
import de.schatter.android.ui.parts.SheetBody
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.said
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.launch
import kotlinx.serialization.json.put
import kotlin.math.roundToInt

/** The colours a new sound takes in turn, so that a fresh board is not all one colour: the web client's. */
internal val SOUND_COLOURS = listOf("#b4553d", "#c08a2e", "#5f7a3a", "#3f7d74", "#44689c", "#7a5a9c", "#a14a78", "#6b6257")

/** Offered beside those: around the wheel, as the native client has them. */
private val MORE_COLOURS = listOf(
    "#bf4040", "#bf8040", "#bfbf40", "#80bf40", "#40bf40", "#40bf80", "#40bfbf", "#4080bf", "#4040bf", "#8040bf", "#bf40bf", "#bf4080",
)

private const val MAX_SLOTS = 64

/** From here on a search is quicker than looking. */
private const val MANY = 9

/** A server's `#rrggbb`, and nothing else a server may say (client/src/lib/colour.ts). */
internal fun hexColour(value: String?): Color? =
    value?.takeIf { Regex("#[0-9a-fA-F]{6}").matches(it) }?.let { Color(0xFF000000 or it.drop(1).toLong(16)) }

/** What writing on [ground] is read in: white, or near black where white would not stand out. */
internal fun inkOn(ground: Color): Color {
    val dark = Color(0xFF1A1A1A)
    return if ((ground.luminance() + 0.05f) / (dark.luminance() + 0.05f) > 1.05f / (ground.luminance() + 0.05f)) dark else Color.White
}

/** What a sound is called after its file, as far as a server takes that for a name. */
internal fun soundName(file: String, max: Int): String {
    val clean = cleanName(file.substringBeforeLast('.', file))
    val short = clean.substring(0, clean.offsetByCodePoints(0, minOf(max, clean.codePointCount(0, clean.length))))
    return cleanName(short).takeIf { nameProblem(it, max) == null } ?: t("people.sound.defaultName")
}

/** A name as it is sent (client/src/lib/util.ts): what breaks a line is a space, a run of them one. */
private fun cleanName(raw: String) = raw.replace(Regex("[\\x00-\\x1f\\x7f-\\x9f]"), " ").replace(Regex("[\\s\\p{Z}]+"), " ").trim()

/** Why a server that allows [max] characters would refuse a name, or null. */
private fun nameProblem(name: String, max: Int): String? = when {
    name.isEmpty() -> t("core.name.empty")
    name.codePointCount(0, name.length) > max -> t("core.name.long", "max" to max)
    name.codePoints().anyMatch { Character.getType(it) == Character.FORMAT.toInt() } -> t("core.name.invisible")
    else -> null
}

/** What is open for changing: one's own sound, or the server's. */
private sealed interface Opened {
    data class Own(val id: String) : Opened
    data class Shared(val id: String) : Opened
}

/**
 * The soundboard (client/src/components/Soundboard.svelte): the server's sounds and one's own as
 * large buttons, played into the call. Editing turns a press into opening what is under it.
 */
@Composable
fun BoxScope.SoundboardSheet(server: String) = Sheet(app.nav::down, t("people.soundboard"), heading = false) {
    val app = app
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val s = servers.firstOrNull { it.address == server }
    val own by app.sounds.list.collectAsStateWithLifecycle()
    var editing by remember { mutableStateOf(false) }
    var opened by remember { mutableStateOf<Opened?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    var asked by remember { mutableStateOf(false) }
    // What the server refuses it says in an error of its own, which names no request.
    LaunchedEffect(server) {
        app.core.frames.collect { f ->
            if (asked && f.server == server && f.t == "error" && f.frame.text("ref") == null) {
                problem = f.frame.text("message")?.take(300)
                asked = false
            }
        }
    }
    val ask: (String, kotlinx.serialization.json.JsonObjectBuilder.() -> Unit) -> Unit = { what, fields ->
        problem = null
        asked = true
        app.core.ask(server, what, fields)
    }
    if (s == null) return@Sheet
    when (val o = opened) {
        is Opened.Own -> own.firstOrNull { it.id == o.id }?.let { sound ->
            BackHandler { opened = null }
            OwnEditor(sound, { problem = it }, problem) { opened = null; problem = null }
            return@Sheet
        }
        is Opened.Shared -> s.soundboard.sounds.firstOrNull { it.id == o.id }?.takeIf { s.atLeast(Role.ADMIN) }?.let { sound ->
            BackHandler { opened = null }
            SharedEditor(s, sound, ask, problem) { opened = null; problem = null }
            return@Sheet
        }
        null -> {}
    }
    Row(Modifier.padding(start = S5, end = S4, bottom = S2), Arrangement.spacedBy(S2), Alignment.CenterVertically) {
        Say(t("people.soundboard"), Modifier.weight(1f).semantics { heading() }, Large)
        if (editing || own.isNotEmpty() || s.atLeast(Role.ADMIN)) Button(t(if (editing) "common.done" else "common.edit"), { editing = !editing }, kind = if (editing) Kind.PRIMARY else Kind.PLAIN)
    }
    SheetBody { Board(s, own, editing, problem, ask, { problem = it }) { opened = it } }
}

@Composable
private fun Board(
    s: Server,
    own: List<OwnSound>,
    editing: Boolean,
    problem: String?,
    ask: (String, kotlinx.serialization.json.JsonObjectBuilder.() -> Unit) -> Unit,
    say: (String?) -> Unit,
    open: (Opened) -> Unit,
) {
    val app = app
    val call by app.core.call.collectAsStateWithLifecycle()
    val playing by app.core.sounds.playing.collectAsStateWithLifecycle()
    val settings by app.store.settings.collectAsStateWithLifecycle()
    var search by remember { mutableStateOf("") }
    val canPlay = app.core.sounds.canPlay(call, s)
    val manage = s.atLeast(Role.ADMIN)
    val slots = s.soundboard.slots.let {
        when (s.me?.role) {
            Role.OWNER, Role.ADMIN -> it.admin
            Role.MOD -> it.mod
            Role.REGULAR, Role.MEMBER -> it.member
            else -> 0
        }
    }

    // Who hears it, before a press plays it to them; or why nobody does.
    val channel = s.channel(call.channel)?.name
    if (!canPlay) Say(t(if (app.core.sounds.silenced(call, s)) "people.sound.silenced" else "people.sound.join"), style = Small, color = look.text2)
    else if (channel != null) Say(t("people.sound.playsTo", "channel" to channel), style = Small, color = look.text2, lines = 1)
    if (problem != null) Say(said(problem), Modifier.semantics { liveRegion = LiveRegionMode.Polite }, Small, look.danger)

    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(S3), Alignment.CenterVertically) {
        Icon("speaker")
        Slider(settings.soundVolume, t("people.soundboardVolume"), Modifier.weight(1f), app.core.sounds::volume) { v -> app.store.set { it.copy(soundVolume = v) } }
    }

    val now = playing?.let { key -> own.firstOrNull { app.sounds.path(it) == key }?.name ?: s.soundboard.sounds.firstOrNull { app.core.sounds.key(s.address, it) == key }?.name }
    if (now != null) Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(RadiusS)).background(look.accentSoft).padding(start = S4),
        Arrangement.spacedBy(S2), Alignment.CenterVertically,
    ) {
        Say(t("android.sound.playing", "name" to now), Modifier.weight(1f), lines = 1)
        Button(t("android.sound.stop"), app.core.sounds::stop, kind = Kind.QUIET, icon = "x")
    }

    if (own.size + s.soundboard.sounds.size >= MANY || search.isNotEmpty())
        Field(search, { search = it.take(64) }, placeholder = t("android.sound.search"))
    val found = { name: String -> name.contains(search.trim(), ignoreCase = true) }

    val addOwn = picker(OwnSounds.MAX_BYTES) { file ->
        val type = file?.type
        say(
            when {
                file == null -> "android.sound.notRead"
                type != null && !type.startsWith("audio/") && !type.startsWith("video/") -> "people.sound.notAudio"
                file.data.size > OwnSounds.MAX_BYTES -> t("people.sound.localTooLarge", "mb" to OwnSounds.MAX_BYTES / 1024 / 1024)
                !app.sounds.add(OwnSound(app.core.newId(), soundName(file.name, 32), SOUND_COLOURS[own.size % SOUND_COLOURS.size]), file.data) -> "android.sound.notKept"
                else -> null
            },
        )
    }
    val limit = s.info?.limits?.avatar?.takeIf { it > 0 } ?: (256 * 1024)
    val addShared = picker(limit) { file ->
        if (file == null) say("android.sound.notRead")
        else if (file.data.size > limit) say(t("people.sound.serverTooLarge", "kb" to limit / 1024))
        else ask("sound_add") {
            put("name", soundName(file.name, nameLimit(s)))
            put("color", SOUND_COLOURS[s.soundboard.sounds.size % SOUND_COLOURS.size])
            put("role", "member")
            put("data", Base64.encodeToString(file.data, Base64.NO_WRAP))
        }
    }

    Section(t("people.mine"), t("people.sound.count", "shown" to minOf(own.size, slots), "total" to slots))
    Pads(
        own.withIndex().filter { found(it.value.name) },
        add = if (own.size < slots) t("people.sound.addMine") to addOwn else null,
    ) { (at, sound) ->
        val path = app.sounds.path(sound)
        Pad(sound.name, sound.color, playing == path, editing || (canPlay && at < slots), { open(Opened.Own(sound.id)) }) {
            if (editing) open(Opened.Own(sound.id)) else app.core.sounds.play(path, settings.soundVolume)
        }
    }
    if (own.size > slots && slots > 0) Say(t("people.sound.fewerSlots"), style = Small, color = look.text3)
    Say(t(if (slots == 0 && own.isEmpty()) "people.sound.noOwn" else "android.sound.ownHere"), style = Small, color = look.text3)

    val shared = s.soundboard.sounds
    Section(t("people.server"))
    Pads(shared.filter { found(it.name) }, add = if (manage) t("people.sound.addServer") to addShared else null) { sound ->
        Pad(
            sound.name, sound.color, playing == app.core.sounds.key(s.address, sound), if (editing) manage else canPlay,
            if (manage) ({ open(Opened.Shared(sound.id)) }) else null,
        ) { if (editing) open(Opened.Shared(sound.id)) else app.core.sounds.play(s.address, sound, settings.soundVolume) }
    }
    if (shared.isEmpty() && !manage) Say(t("people.sound.noneForRole"), style = Small, color = look.text3)
    if (search.isNotBlank() && own.none { found(it.name) } && shared.none { found(it.name) })
        Say(t("chat.emoji.none"), style = Small, color = look.text2)
    if (editing && s.atLeast(Role.OWNER)) SoundSlotsField(s) { slots ->
        ask("sound_slots") { put("member", slots.member); put("mod", slots.mod); put("admin", slots.admin) }
    }
}

private fun nameLimit(s: Server) = s.info?.limits?.name?.takeIf { it > 0 } ?: 32

/** Has the person choose a sound on the phone; [then] is given it, or null where it cannot be read. */
@Composable
private fun picker(max: Int, then: suspend (Picked?) -> Unit): () -> Unit {
    val app = app
    val now by rememberUpdatedState(then)
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.GetContent()) { uri: Uri? ->
        if (uri != null) app.scope.launch { now(pick(app.context.contentResolver, uri, max)) }
    }
    return {
        try {
            launcher.launch("audio/*")
        } catch (_: android.content.ActivityNotFoundException) {
            app.nav.remark = "android.sound.notRead"
        }
    }
}

@Composable
private fun Section(title: String, count: String? = null) =
    Row(Modifier.padding(top = S2), Arrangement.spacedBy(S2), Alignment.CenterVertically) {
        Say(title, Modifier.semantics { heading() }, BodyStrong)
        if (count != null) Say(count, style = Small, color = look.text3)
    }

/** Three in a row, whatever [list] holds; and the button that adds one at the end. */
@Composable
private fun <T> Pads(list: List<T>, add: Pair<String, () -> Unit>?, pad: @Composable RowScope.(T) -> Unit) {
    val cells: List<T?> = if (add != null) list + null else list
    if (cells.isEmpty()) return
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(S2)) {
        for (row in cells.chunked(3)) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(S2)) {
            for (cell in row) {
                if (cell != null) pad(cell)
                else if (add != null) Box(Modifier.weight(1f).press(add.second, ground = look.fill, label = add.first).height(PAD), Alignment.Center) { Icon("plus") }
            }
            repeat(3 - row.size) { Spacer(Modifier.weight(1f)) }
        }
    }
}

private val PAD = 64.dp

@Composable
private fun RowScope.Pad(name: String, colour: String?, on: Boolean, enabled: Boolean, onLong: (() -> Unit)?, onClick: () -> Unit) {
    val colour = hexColour(colour) ?: hexColour(SOUND_COLOURS.last())!!
    val ground = if (enabled) colour else colour.copy(alpha = 0.45f)
    // What plays draws in a little, for a ring that stands off its colour, whatever that is.
    val ring = if (on) Modifier.border(2.dp, look.text, RoundedCornerShape(Radius)).padding(S1) else Modifier
    Box(
        Modifier.weight(1f).height(PAD).then(ring)
            .press(onClick, enabled, ground = ground, pressed = colour.copy(alpha = 0.7f), onLong = onLong)
            .semantics { selected = on }.padding(horizontal = S2),
        Alignment.Center,
    ) { Say(name, style = SmallStrong, color = inkOn(colour), align = TextAlign.Center, lines = 2) }
}

// ---------------------------------------------------------------- changing

@Composable
private fun EditorHead(title: String, close: () -> Unit) =
    Row(Modifier.padding(start = S2, end = S5, bottom = S2), verticalAlignment = Alignment.CenterVertically) {
        IconButton("left", t("android.back"), close)
        Say(title, Modifier.weight(1f).semantics { heading() }, Large, lines = 1)
    }

@Composable
private fun androidx.compose.foundation.layout.ColumnScope.OwnEditor(sound: OwnSound, say: (String?) -> Unit, problem: String?, close: () -> Unit) {
    val app = app
    var name by remember(sound) { mutableStateOf(sound.name) }
    var colour by remember(sound) { mutableStateOf(sound.color) }
    EditorHead(sound.name, close)
    SheetBody {
        if (problem != null) Say(said(problem), Modifier.semantics { liveRegion = LiveRegionMode.Polite }, Small, look.danger)
        Field(name, { name = it.take(32) }, label = t("common.name"))
        ColourField(colour) { colour = it }
        val next = sound.copy(name = name.trim().ifEmpty { sound.name }, color = colour)
        Finish(next != sound && hexColour(colour) != null, {
            app.scope.launch { if (app.sounds.put(next)) close() else say("android.sound.notKept") }
        }) {
            app.nav.up(
                Place.Confirm(t("people.sound.deleteOwnAsk"), sound.name, t("common.delete")) {
                    app.core.sounds.forget(app.sounds.path(sound))
                    app.scope.launch { if (app.sounds.remove(sound)) close() else say("android.sound.notKept") }
                },
            )
        }
    }
}

@Composable
private fun androidx.compose.foundation.layout.ColumnScope.SharedEditor(
    s: Server,
    sound: Sound,
    ask: (String, kotlinx.serialization.json.JsonObjectBuilder.() -> Unit) -> Unit,
    problem: String?,
    close: () -> Unit,
) {
    val app = app
    val before = sound.color ?: SOUND_COLOURS.last()
    var name by remember(sound) { mutableStateOf(sound.name) }
    var colour by remember(sound) { mutableStateOf(before) }
    var role by remember(sound) { mutableStateOf(sound.role) }
    // What the server would refuse in a new name is said here and not sent.
    val clean = cleanName(name)
    val wrong = if (clean == sound.name) null else nameProblem(clean, nameLimit(s))
    EditorHead(sound.name, close)
    SheetBody {
        val said = wrong ?: problem
        if (said != null) Say(said(said), Modifier.semantics { liveRegion = LiveRegionMode.Polite }, Small, look.danger)
        Field(name, { name = it.take(256) }, label = t("common.name"))
        ColourField(colour) { colour = it }
        Column(verticalArrangement = Arrangement.spacedBy(S2)) {
            Label(t("people.sound.whoMayPlay"))
            Segments(
                listOf(Role.MEMBER to t("people.sound.everyone"), Role.MOD to t("people.sound.modsUp"), Role.ADMIN to t("people.sound.admins")),
                role, { role = it },
            )
        }
        val changed = clean != sound.name || colour != before || role != sound.role
        Finish(changed && wrong == null && hexColour(colour) != null, {
            ask("sound_update") {
                put("id", sound.id); put("name", clean); put("role", role.name.lowercase())
                // A sound without a colour of its own stays without one until it is given one.
                if (sound.color != null || colour != before) put("color", colour)
            }
            close()
        }) {
            app.nav.up(
                Place.Confirm(t("people.sound.deleteAsk"), sound.name, t("common.delete")) {
                    app.core.sounds.forget(app.core.sounds.key(s.address, sound))
                    ask("sound_delete") { put("id", sound.id) }
                    close()
                },
            )
        }
    }
}

@Composable
private fun Finish(changed: Boolean, save: () -> Unit, delete: () -> Unit) = Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(S3)) {
    Button(t("common.delete"), delete, Modifier.weight(1f), Kind.DANGER, icon = "trash")
    Button(t("common.save"), save, Modifier.weight(1f), Kind.PRIMARY, enabled = changed)
}

@Composable
private fun ColourField(colour: String, onChange: (String) -> Unit) = Column(verticalArrangement = Arrangement.spacedBy(S2)) {
    Label(t("people.sound.colour"))
    for (row in (SOUND_COLOURS + MORE_COLOURS).chunked(7)) Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
        for (hex in row) {
            val on = hex.equals(colour, ignoreCase = true)
            Box(Modifier.size(Touch).press({ onChange(hex) }, radius = Touch / 2, label = hex, role = androidx.compose.ui.semantics.Role.RadioButton).semantics { selected = on }, Alignment.Center) {
                Box(Modifier.size(32.dp).clip(CircleShape).background(hexColour(hex)!!), Alignment.Center) {
                    if (on) Icon("check", color = inkOn(hexColour(hex)!!))
                }
            }
        }
        repeat(7 - row.size) { Spacer(Modifier.size(Touch)) }
    }
    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(S3), Alignment.CenterVertically) {
        Box(Modifier.size(HControl).clip(RoundedCornerShape(RadiusS)).background(hexColour(colour) ?: look.fill))
        Field(colour, { onChange(it.trim().take(7).lowercase()) }, Modifier.weight(1f), placeholder = t("android.sound.hexColour"), keyboard = KeyboardOptions(autoCorrectEnabled = false))
    }
}

/** How many sounds of their own each role may keep: the owner's to set (client/src/components/Dialogs.svelte). */
@Composable
fun SoundSlotsField(s: Server, save: (SoundSlots) -> Unit) = Column(Modifier.padding(top = S2), Arrangement.spacedBy(S2)) {
    val now = s.soundboard.slots
    val of = { slots: SoundSlots -> listOf(slots.member, slots.mod, slots.admin).map(Int::toString) }
    var typed by remember(now) { mutableStateOf(of(now)) }
    Say(t("dialogs.sound.lead"), style = BodyStrong)
    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(S3)) {
        for ((at, role) in listOf("dialogs.sound.members", "dialogs.sound.mods", "dialogs.sound.admins").withIndex())
            Field(
                typed[at], { v -> typed = typed.toMutableList().also { it[at] = v.filter(Char::isDigit).take(2) } },
                Modifier.weight(1f), label = t(role), keyboard = KeyboardOptions(keyboardType = KeyboardType.Number),
            )
    }
    Say(t("android.sound.slotsNote"), style = Small, color = look.text3)
    val (member, mod, admin) = typed.map { (it.toIntOrNull() ?: 0).coerceAtMost(MAX_SLOTS) }
    val next = SoundSlots(member, mod, admin)
    if (typed != of(now)) Button(t("common.save"), { typed = of(next); if (next != now) save(next) }, Modifier.fillMaxWidth(), Kind.PRIMARY)
}

/** How loud, 0 to 1. [onMove] while it is moved, [onSet] when it was let go. */
@Composable
private fun Slider(value: Float, label: String, modifier: Modifier = Modifier, onMove: (Float) -> Unit = {}, onSet: (Float) -> Unit) {
    var moved by remember(value) { mutableFloatStateOf(value) }
    val move by rememberUpdatedState(onMove)
    val set by rememberUpdatedState(onSet)
    val l = look
    Box(
        modifier.heightIn(min = Touch).height(Touch)
            .semantics {
                contentDescription = label
                progressBarRangeInfo = ProgressBarRangeInfo(moved, 0f..1f, 19)
                setProgress { v -> val to = whole(v); moved = to; move(to); set(to); true }
            }
            .pointerInput(Unit) {
                awaitEachGesture {
                    val at = { x: Float -> val r = KNOB.toPx(); moved = whole((x - r) / (size.width - 2 * r)); move(moved) }
                    val down = awaitFirstDown()
                    down.consume()
                    at(down.position.x)
                    horizontalDrag(down.id) { it.consume(); at(it.position.x) }
                    set(moved)
                }
            }
            .drawBehind {
                val r = KNOB.toPx()
                val (y, h) = size.height / 2 to 4.dp.toPx()
                val x = r + (size.width - 2 * r) * moved
                drawRoundRect(l.fillHover, Offset(r, y - h / 2), Size(size.width - 2 * r, h), CornerRadius(h))
                drawRoundRect(l.accent, Offset(r, y - h / 2), Size(x - r, h), CornerRadius(h))
                drawCircle(l.accent, r, Offset(x, y))
            },
    )
}

private val KNOB = 10.dp

/** Whole per cents, as the web client's slider has them. */
private fun whole(v: Float) = if (v.isNaN()) 0f else (v.coerceIn(0f, 1f) * 100).roundToInt() / 100f
