package de.schatter.android.ui.chat

import android.content.res.AssetManager
import android.graphics.Paint
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import de.schatter.android.core.WireJson
import de.schatter.android.ui.Words
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Field
import de.schatter.android.ui.parts.Label
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Sheet
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.LocalCalm
import de.schatter.android.ui.theme.RadiusS
import de.schatter.android.ui.theme.S1
import de.schatter.android.ui.theme.S2
import de.schatter.android.ui.theme.S3
import de.schatter.android.ui.theme.S4
import de.schatter.android.ui.theme.S5
import de.schatter.android.ui.theme.Touch
import de.schatter.android.ui.theme.look
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import java.text.Normalizer

/** Without accents and capitals, so that "mude" finds "müde". */
private fun plainly(s: String): String = Normalizer.normalize(s.lowercase(), Normalizer.Form.NFD).filter { it.category != CharCategory.NON_SPACING_MARK }

/** An emoji and what it is called: in English as the web client has it, in German from [de] (locales/emoji.mjs). */
class Emoji(val sign: String, private val en: String, de: String?) {
    private val german = de?.substringBefore('|')
    private val foundEn = plainly(en)
    private val foundDe = de?.let { plainly(it) }

    fun name(language: String): String = if (language == "de") german ?: en else en

    /** How well [words] fit: 0 the name begins with one, 1 it is in the name or beside it, null not at all. */
    internal fun fit(words: List<String>, language: String): Int? {
        val own = if (language == "de") foundDe ?: foundEn else foundEn
        // The English names are found in every language: they are what the web client knows.
        if (!words.all { it in own || it in foundEn }) return null
        return if ((" " + own.substringBefore('|')).contains(" " + words[0])) 0 else 1
    }
}

class EmojiGroup(internal val name: String, val items: List<Emoji>) {
    val title: String get() = GROUPS[name]?.let { t(it) } ?: name

    private companion object {
        /** The names of the groups in the data, and the words for them. */
        val GROUPS = mapOf(
            "Smileys & Emotion" to "chat.emoji.group.smileys", "People & Body" to "chat.emoji.group.people",
            "Animals & Nature" to "chat.emoji.group.animals", "Food & Drink" to "chat.emoji.group.food",
            "Travel & Places" to "chat.emoji.group.travel", "Activities" to "chat.emoji.group.activities",
            "Objects" to "chat.emoji.group.objects", "Symbols" to "chat.emoji.group.symbols", "Flags" to "chat.emoji.group.flags",
        )
    }
}

/** The web client's list (client/src/data/emoji.json), read when it is first looked at. */
object EmojiList {
    var groups: List<EmojiGroup> by mutableStateOf(emptyList())
        private set

    suspend fun load(assets: AssetManager) {
        if (groups.isEmpty()) groups = withContext(Dispatchers.Default) { read(assets) }
    }

    fun read(assets: AssetManager): List<EmojiGroup> {
        fun json(path: String) = WireJson.parseToJsonElement(assets.open(path).bufferedReader().use { it.readText() })
        val german = json("emoji/de.json").jsonObject
        val all = json("emoji.json").jsonArray.map { g ->
            EmojiGroup(g.jsonObject.getValue("name").jsonPrimitive.content, g.jsonObject.getValue("items").jsonArray.map { item ->
                val (sign, name) = item.jsonArray.map { it.jsonPrimitive.content }
                Emoji(sign, name, german[sign]?.jsonPrimitive?.content)
            })
        }
        // An older phone lacks the newer ones, and would draw a box, or a flag's two letters.
        val paint = Paint()
        val drawn = all.map { g -> EmojiGroup(g.name, g.items.filter { paint.hasGlyph(it.sign) }) }.filter { it.items.isNotEmpty() }
        return drawn.ifEmpty { all }
    }

    fun name(sign: String): String = groups.firstNotNullOfOrNull { g -> g.items.firstOrNull { it.sign == sign } }?.name(Words.language) ?: sign

    /** What a search finds: those that every word of [query] fits, null for a search of nothing. */
    fun find(query: String, language: String): List<Emoji>? {
        val words = plainly(query).split(Regex("\\s+")).filter { it.isNotEmpty() }
        if (words.isEmpty()) return null
        return groups.flatMap { it.items }.mapNotNull { e -> e.fit(words, language)?.let { e to it } }
            .sortedBy { it.second }.take(FOUND).map { it.first }
    }

    private const val FOUND = 120
}

/** How many of the ones used last, and the quick ones, stand on top. */
internal const val TOP = 16
private val QUICK = listOf("👍", "❤️", "😂", "🎉", "😮", "😢", "🙏", "👀")

fun topEmoji(recent: List<String>): List<String> = (recent + QUICK.filter { it !in recent }).take(TOP)

/** As a picture to choose; the same however large the writing is, or its cell would cut it. */
private val EmojiSize = 26.dp
private val TabSize = 20.dp

@Composable
private fun Sign(sign: String, size: Dp, modifier: Modifier = Modifier) = with(LocalDensity.current) {
    Say(sign, modifier, TextStyle(fontSize = size.toSp(), lineHeight = 1.2.em), align = TextAlign.Center, lines = 1)
}

/**
 * The emoji by group, the ones used last on top, with a tab for each group; or what a search for
 * [query] finds. The place in the list is [state]'s.
 */
@Composable
fun ColumnScope.EmojiBoard(query: String, onPick: (String) -> Unit, state: LazyGridState = rememberLazyGridState()) {
    val app = app
    LaunchedEffect(Unit) { EmojiList.load(app.context.assets) }
    val groups = EmojiList.groups
    val language = Words.language
    // As they were when this opened: they do not move under the finger.
    val top = remember { topEmoji(app.composers.recent) }
    val pick = { sign: String -> app.composers.used(sign); onPick(sign) }
    val found = remember(query, groups, language) { EmojiList.find(query, language) }

    if (found == null) EmojiTabs(groups, top.size, state)
    val grid = Modifier.weight(1f).fillMaxWidth()
    val room = PaddingValues(start = S3, end = S3, bottom = S3)
    if (found != null) {
        if (found.isEmpty() && groups.isNotEmpty()) Say(t("chat.emoji.none"), grid.padding(S5), color = look.text3, align = TextAlign.Center)
        else LazyVerticalGrid(GridCells.Adaptive(Touch), grid, contentPadding = room) {
            items(found, key = { it.sign }) { e -> Cell(e.sign, e.name(language), pick) }
        }
        return
    }
    LazyVerticalGrid(GridCells.Adaptive(Touch), grid, state, room) {
        items(top, key = { "top $it" }) { sign -> Cell(sign, EmojiList.name(sign), pick) }
        for (g in groups) {
            item(g.title, { GridItemSpan(maxLineSpan) }) { Label(g.title, Modifier.padding(start = S1, top = S4, bottom = S1).semantics { heading() }) }
            items(g.items, key = { it.sign }) { e -> Cell(e.sign, e.name(language), pick) }
        }
    }
}

@Composable
private fun Cell(sign: String, name: String, pick: (String) -> Unit) =
    Box(Modifier.height(Touch).press({ pick(sign) }, label = name), Alignment.Center) { Sign(sign, EmojiSize) }

/** A tab for each group, by its first emoji; [top] stand before the first. */
@Composable
private fun EmojiTabs(groups: List<EmojiGroup>, top: Int, state: LazyGridState) {
    val scope = rememberCoroutineScope()
    val calm = LocalCalm.current
    // Where the heading of each group is in the grid, after the ones on top.
    val starts = remember(groups, top) { groups.runningFold(top) { at, g -> at + 1 + g.items.size }.dropLast(1) }
    val at by remember(starts) {
        derivedStateOf {
            if (state.canScrollBackward && !state.canScrollForward) starts.lastIndex
            else starts.indexOfLast { it <= state.firstVisibleItemIndex }
        }
    }
    Row(Modifier.fillMaxWidth().heightIn(min = Touch).padding(horizontal = S3).padding(bottom = S1), Arrangement.SpaceBetween) {
        for ((i, g) in groups.withIndex()) {
            val on = i == at
            Box(
                Modifier.weight(1f).height(Touch)
                    .press(
                        { scope.launch { if (calm) state.scrollToItem(starts[i]) else state.animateScrollToItem(starts[i]) } },
                        radius = RadiusS, ground = if (on) look.fill else Color.Transparent, label = g.title, role = Role.Tab,
                    ).semantics { selected = on },
                Alignment.Center,
            ) { Sign(g.items.first().sign, TabSize, Modifier.alpha(if (on) 1f else 0.6f)) }
        }
    }
}

/** Chooses one emoji: [title] says for what. [search]: the keyboard comes at once. */
@Composable
internal fun BoxScope.EmojiSheet(title: String, search: Boolean, pick: (String) -> Unit) {
    val app = app
    var query by remember { mutableStateOf("") }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { if (search) focus.requestFocus() }
    Sheet(app.nav::down, title, heading = false) {
        // As high as it is with everything in it, whatever a search finds: it does not jump about.
        Column(Modifier.weight(1f, fill = false).height(SheetHeight)) {
            Field(
                query, { query = it.take(64) }, Modifier.focusRequester(focus).padding(horizontal = S4).padding(top = S1, bottom = S2),
                placeholder = t("chat.emoji.search"), keyboard = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Search),
            )
            EmojiBoard(query, { app.nav.down(); pick(it) })
        }
    }
}

private val SheetHeight = 480.dp

@Composable
fun BoxScope.EmojiSheet(pick: (String) -> Unit, search: Boolean = false) = EmojiSheet(t("chat.emoji.choose"), search, pick)
