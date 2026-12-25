package de.schatter.android.platform

import android.annotation.SuppressLint
import android.app.Notification
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.ConnectivityManager
import android.net.Network
import android.net.Uri
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.provider.Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS
import android.provider.Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.ProcessLifecycleOwner
import de.schatter.android.AppState
import de.schatter.android.MainActivity
import de.schatter.android.R
import de.schatter.android.SchatterApp
import de.schatter.android.core.Server
import de.schatter.android.core.putAway
import de.schatter.android.core.Status
import de.schatter.android.ui.Place
import de.schatter.android.ui.t
import de.schatter.android.ui.tn
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

/** Between two tries at a server the core gave up on, while the person wants to stay connected. */
private const val AGAIN = 15 * 60_000L

/**
 * Whether the app is in front, whether there is a network, and staying connected while the app is
 * closed. Schatter has no push server and uses nobody else's: a message can only reach a phone
 * that is connected to its server. So the person chooses: either Android pauses the app soon after
 * they leave it, or [ConnectedService] keeps the connections, with a quiet notification that says so.
 */
class Connected(private val app: AppState) {
    private val context = app.context
    /** What was said and asked once. */
    private val once = context.getSharedPreferences("connected", Context.MODE_PRIVATE)

    internal val inFront = MutableStateFlow(false)
    /** The app is what the person looks at. */
    val front: StateFlow<Boolean> = inFront.asStateFlow()

    internal val online = MutableStateFlow(true)

    /** Whether the connections are to be kept: chosen, and there is somewhere to be connected to. */
    val wanted: Boolean
        get() = app.store.settings.value.stayConnected && app.identities.value.isNotEmpty() && app.core.servers.value.isNotEmpty()

    // Resumed, not only started: a call in a small window over other apps shows no chat.
    private val watch = LifecycleEventObserver { _, e ->
        if (e == Lifecycle.Event.ON_RESUME) inFront.value = true
        if (e == Lifecycle.Event.ON_PAUSE) inFront.value = false
    }
    private val network = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) { app.scope.launch { online.value = true; wake() } }
        override fun onLost(network: Network) { app.scope.launch { online.value = false } }
    }

    /** With [AppState.close]. */
    fun stop() {
        ProcessLifecycleOwner.get().lifecycle.removeObserver(watch)
        try {
            context.getSystemService(ConnectivityManager::class.java)?.unregisterNetworkCallback(network)
        } catch (_: IllegalArgumentException) {
            // It never was.
        }
    }

    fun start() {
        ProcessLifecycleOwner.get().lifecycle.addObserver(watch)
        try {
            context.getSystemService(ConnectivityManager::class.java)?.registerDefaultNetworkCallback(network)
        } catch (e: RuntimeException) {
            // More callbacks than Android allows an app, or a phone that will not say: the core's own waits remain.
            Log.w("schatter", "nobody tells when the network is back", e)
        }
        app.scope.launch {
            front.collect { now ->
                if (now) wake() else if (app.core.servers.value.any(Server::ready)) once.edit().putBoolean("left", true).apply()
            }
        }
        app.scope.launch {
            combine(app.store.settings.map { it.stayConnected }, app.identities.map { it.size }, app.core.servers.map { it.size }, front) { _, _, _, _ -> wanted to front.value }
                .distinctUntilChanged().collect { keep() }
        }
        app.scope.launch {
            combine(front, app.core.servers) { now, all -> now && all.any { it.ready && it.wroteToUs() } }.distinctUntilChanged().collect { if (it) tellOnce() }
        }
    }

    /** Whatever waits for its next try goes now, and what was given up on too: the network or the person is back. */
    fun wake() {
        app.core.wake()
        for (s in app.core.servers.value) if (s.status == Status.UNREACHABLE) app.core.retry(s.address)
    }

    /** Starts or ends the service, as it is wanted. */
    fun keep() {
        if (!wanted) {
            // One that was asked for and is not up yet ends itself when it sees that.
            if (ConnectedService.up) context.stopService(Intent(context, ConnectedService::class.java))
        } else if (!ConnectedService.up) try {
            ContextCompat.startForegroundService(context, Intent(context, ConnectedService::class.java))
        } catch (e: IllegalStateException) {
            // Android lets no app start one from behind; it is tried again when the app is in front.
            Log.w("schatter", "not allowed to stay connected now", e)
        }
    }

    /**
     * How the app hears of messages is told once, and not at the first start, where it would mean
     * nothing: when the person comes back and finds that someone wrote to them meanwhile. The
     * permission to notify is asked for there too.
     */
    private fun tellOnce() {
        if (!once.getBoolean("left", false) || once.getBoolean("told", false)) return
        if (app.store.settings.value.stayConnected || app.nav.sheets.isNotEmpty() || app.nav.pages.isNotEmpty()) return
        once.edit().putBoolean("told", true).apply()
        app.nav.up(Place.WhileAway)
    }

    /** Whether Android leaves the app alone while the phone lies still. */
    val spared: Boolean get() = context.getSystemService(PowerManager::class.java)?.isIgnoringBatteryOptimizations(context.packageName) != false

    /** Android's own question whether to do that; only ever asked by a button. */
    // Without a push service to wake it, this app is what the exemption is there for.
    @SuppressLint("BatteryLife")
    fun askToBeSpared(from: Context) {
        val ways = listOf(
            Intent(ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.fromParts("package", context.packageName, null)),
            Intent(ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS),
        )
        for (way in ways) try {
            return from.startActivity(way)
        } catch (_: RuntimeException) {
            // Not every phone has the first, and some have neither.
        }
    }
}

/** Unread, and said to us: a conversation, or a channel with mentions. */
private fun Server.wroteToUs() = channels.any { it.mentions > 0 } || dms.any { !it.putAway && unread(it) }

/**
 * Keeps the app running and so its connections. It does nothing itself: the core has them.
 *
 * Its type is `specialUse`, because none of the others is true: `dataSync` is for a transfer that
 * ends (and is ended after six hours), `remoteMessaging` for the messages of another device of
 * one's own. This one waits for messages for as long as the person wants it to.
 */
class ConnectedService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private var state: AppState? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val app = state ?: (application as? SchatterApp)?.state
        try {
            // Always first, wanted or not: Android ends an app that asked for this and does not do it.
            val type = if (Build.VERSION.SDK_INT >= 34) ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE else 0
            ServiceCompat.startForeground(this, ID, notification(this, app), type)
        } catch (e: RuntimeException) {
            // Started again by Android itself, from behind, where newer ones do not allow it.
            Log.w("schatter", "not allowed to stay connected now", e)
            stopSelf()
            return START_NOT_STICKY
        }
        if (app?.connected?.wanted != true) {
            stopSelf()
            return START_NOT_STICKY
        }
        if (state == null) {
            state = app
            up = true
            watch(app)
        }
        return START_STICKY
    }

    private fun watch(app: AppState) {
        scope.launch {
            combine(app.core.servers.map { all -> all.count(Server::ready) }, app.connected.online) { ready, online -> ready to online }
                .distinctUntilChanged().collect { show(app) }
        }
        scope.launch {
            while (true) {
                delay(AGAIN)
                app.connected.wake()
            }
        }
    }

    @SuppressLint("MissingPermission")
    private fun show(app: AppState) {
        val manager = NotificationManagerCompat.from(this)
        if (manager.areNotificationsEnabled()) manager.notify(ID, notification(this, app))
    }

    override fun onDestroy() {
        up = false
        scope.cancel()
        super.onDestroy()
    }

    companion object {
        const val ID = 2

        /** Whether it runs. */
        @Volatile var up = false
            internal set

        internal fun notification(context: Context, app: AppState?): Notification {
            Channels.make(context)
            val ready = app?.core?.servers?.value?.count(Server::ready) ?: 0
            val words = when {
                app?.connected?.online?.value == false -> t("android.stay.noNetwork")
                ready == 0 -> t("android.stay.connecting")
                else -> tn("android.stay.on", ready)
            }
            val open = PendingIntent.getActivity(context, 0, Intent(context, MainActivity::class.java).setAction("schatter.stay"), PendingIntent.FLAG_IMMUTABLE)
            val stop = PendingIntent.getBroadcast(context, 0, Intent(context, NotifyActions::class.java).setAction(NotifyActions.STOP), PendingIntent.FLAG_IMMUTABLE)
            return NotificationCompat.Builder(context, Channels.STAYING)
                .setSmallIcon(R.drawable.ic_notify)
                .setContentTitle(words)
                .setContentIntent(open)
                .setOngoing(true).setSilent(true).setShowWhen(false)
                .setCategory(NotificationCompat.CATEGORY_SERVICE)
                .setVisibility(NotificationCompat.VISIBILITY_SECRET)
                .addAction(0, t("android.stay.stop"), stop)
                .build()
        }
    }
}

/** The phone was started, or the app updated: whoever chose to stay connected is again. */
class StartAgain : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_BOOT_COMPLETED && intent.action != Intent.ACTION_MY_PACKAGE_REPLACED) return
        // Looked up before the app is woken: for everyone else nothing is started.
        if (!Store(context).settings.value.stayConnected) return
        (context.applicationContext as? SchatterApp)?.state?.connected?.keep()
    }
}
