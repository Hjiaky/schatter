package de.schatter.android

import de.schatter.android.core.Own
import de.schatter.android.core.Server
import de.schatter.android.core.text
import de.schatter.android.ui.settings.cleanName
import de.schatter.android.ui.settings.nameProblem
import de.schatter.android.ui.settings.NAME_MOST
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.put

// What can be done with one's identities, as the native client does it (native/src/net.rs,
// `SetName`, `AddIdentity`, `RemoveIdentity`): the first goes to every server no other was chosen
// for, and is never removed.

/**
 * Does something a server answers only by refusing (a name, a picture: it takes a few of them and
 * then one every five seconds), and says so if one does.
 */
fun AppState.heeding(act: suspend () -> Unit) {
    scope.launch {
        val no = withTimeoutOrNull(5000) { core.frames.first { it.t == "error" && it.frame.text("ref") == null } } ?: return@launch
        nav.remark = if (no.frame.text("code") == "guest") "core.guest.refused" else no.frame.text("message") ?: no.frame.text("code")
    }
    scope.launch { act() }
}

/** The most identities the core takes (`MAX_IDENTITIES` in android/rust/src/engine.rs). */
const val MAX_IDENTITIES = 32

/** The connected servers an identity is on. */
private fun AppState.whereIs(id: String): List<Server> = core.servers.value.filter { it.ready && it.me?.id == id }

/** The characters a name may have: it goes to every server the identity is on, so the least any of them allows. */
fun AppState.nameLimit(id: String): Int = whereIs(id).mapNotNull { it.info?.limits?.name }.filter { it > 0 }.fold(NAME_MOST, ::minOf)

/** Calls an identity [raw] here and on every server it is on. False for a name a server would refuse. */
fun AppState.rename(id: String, raw: String): Boolean {
    val name = cleanName(raw)
    if (store.unreadable || nameProblem(name, nameLimit(id)) != null) return false
    setIdentities(identities.value.map { if (it.id == id) it.copy(name = name) else it })
    heeding { for (s in whereIs(id)) core.ask(s.address, "set_name") { put("name", name) } }
    return true
}

/** Keeps one more. It goes to no server until it is chosen for one. Null, or why not: a key of the words. */
fun AppState.keepIdentity(own: Own): String? {
    if (store.unreadable) return "android.settings.identity.locked"
    if (identities.value.any { it.id == own.id }) return "android.settings.identity.already"
    if (identities.value.size >= MAX_IDENTITIES) return "android.settings.identity.tooMany"
    // A file may say any name, also one no server takes, or none: then the first one's stands in.
    val name = cleanName(own.name).takeIf { nameProblem(it, NAME_MOST) == null } ?: identities.value.firstOrNull()?.name.orEmpty()
    setIdentities(identities.value + own.copy(name = name))
    return null
}

/** Forgets an identity and its pictures. Its servers are joined as the first from now on. */
fun AppState.forgetIdentity(id: String) {
    val all = identities.value
    if (store.unreadable || all.none { it.id == id } || all.first().id == id) return
    // First, while the core still has both: it would go on naming the one that is gone.
    for (s in core.servers.value) if (goesTo(s.address)?.id == id) use(s.address, null)
    setIdentities(all.filter { it.id != id })
    ownPictures.forget(id)
}

/** The name an identity's file has: it says whose it is and nothing more (`identityFileName` in client/src/lib/identity.ts). */
fun fileNameOf(own: Own): String = "schatter-${own.id.take(8)}.schatter-identity"
