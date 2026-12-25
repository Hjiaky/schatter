package de.schatter.android.platform

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.IBinder
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import de.schatter.android.MainActivity
import de.schatter.android.R
import de.schatter.android.core.CallState
import de.schatter.android.core.CallStatus
import de.schatter.android.core.Server
import de.schatter.android.ui.Words
import de.schatter.android.ui.t
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

/**
 * Keeps the app, its microphone and its connections alive while in a call, and says so in a
 * notification from which one mutes and leaves. It does nothing else: the call is [PhoneVoice]'s,
 * which starts and stops this.
 */
class VoiceService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private var watch: Job? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val phone = PhoneVoice.current
        if (phone == null || !phone.core.call.value.on) {
            // Pressed in a notification whose call is over.
            stopSelf()
            return START_NOT_STICKY
        }
        when (intent?.action) {
            MUTE -> phone.mute(true)
            UNMUTE -> phone.mute(false)
            LEAVE -> phone.core.voice.leave()
            // A press comes from outside the app, where a phone may refuse what it allowed before.
            else -> if (!toFront(phone)) {
                stopSelf()
                return START_NOT_STICKY
            }
        }
        if (watch == null) watch = scope.launch {
            combine(phone.core.call, phone.core.servers, phone.held, phone.settings) { call, servers, held, settings ->
                Shown(call.copy(watching = emptyList()), servers.of(call), servers.channelOf(call), held, settings.language)
            }.distinctUntilChanged().drop(1).collect {
                if (it.call.on) getSystemService(NotificationManager::class.java).notify(ID, notification(phone))
            }
        }
        // Without the app there is no call to come back to.
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }

    /** What the notification depends on. */
    private data class Shown(val call: CallState, val server: String, val channel: String?, val held: Boolean, val language: String)

    /** False if the phone allows neither: the app is not on the screen, and was not lately. */
    @SuppressLint("InlinedApi") // ServiceCompat leaves out what a phone does not know.
    private fun toFront(phone: PhoneVoice): Boolean {
        val shown = notification(phone)
        // Android 14 refuses the type of a microphone one may not use. Who only listens plays something.
        val types = listOfNotNull(
            ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE.takeIf { phone.mayRecord },
            ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK,
        )
        return types.any { type ->
            try {
                ServiceCompat.startForeground(this, ID, shown, type)
                true
            } catch (e: SecurityException) {
                Log.w("schatter", "the service of the call may not have type $type", e)
                false
            } catch (e: IllegalStateException) {
                Log.w("schatter", "the service of the call may not come to the front", e)
                false
            }
        }
    }

    private fun notification(phone: PhoneVoice): Notification {
        val call = phone.core.call.value
        val servers = phone.core.servers.value
        Words.use(phone.settings.value.language)
        // Its name is in the phone's settings, and follows the language as the rest does.
        getSystemService(NotificationManager::class.java).createNotificationChannel(
            NotificationChannel(CHANNEL, t("sidebar.section.voice"), NotificationManager.IMPORTANCE_LOW).apply { setShowBadge(false) },
        )
        val state = when {
            phone.held.value -> "android.voice.held"
            call.status == CallStatus.CONNECTING -> "android.voice.connecting"
            call.status == CallStatus.RECONNECTING -> "android.voice.reconnecting"
            call.deafened -> "sidebar.voice.stateDeafened"
            call.muted -> "android.voice.muted"
            else -> "android.voice.on"
        }
        val open = Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
            .putExtra(MainActivity.EXTRA_SERVER, call.server).putExtra(MainActivity.EXTRA_CHANNEL, call.channel)
        val server = servers.of(call)
        return NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_notify)
            .setContentTitle(servers.channelOf(call) ?: server)
            .setContentText(t(state))
            .setSubText(server)
            .setCategory(NotificationCompat.CATEGORY_CALL)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setShowWhen(false)
            // Otherwise it may come ten seconds late.
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .setContentIntent(PendingIntent.getActivity(this, 0, open, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE))
            .apply {
                // Whoever has not allowed the microphone cannot be asked for it from here.
                if (phone.mayRecord) {
                    if (call.muted) addAction(0, t("sidebar.voice.unmute"), press(UNMUTE)) else addAction(0, t("sidebar.voice.mute"), press(MUTE))
                }
            }
            .addAction(0, t("sidebar.voice.leave"), press(LEAVE))
            .build()
    }

    private fun press(what: String): PendingIntent =
        PendingIntent.getService(this, 0, Intent(this, VoiceService::class.java).setAction(what), PendingIntent.FLAG_IMMUTABLE)

    // The names are a server's word: the phone need not carry more of them than it can show.
    private fun List<Server>.of(call: CallState) = (firstOrNull { it.address == call.server }?.name ?: "").take(NAME)
    private fun List<Server>.channelOf(call: CallState) = firstOrNull { it.address == call.server }?.channel(call.channel)?.name?.take(NAME)

    companion object {
        /** Among the ids of this app's notifications. */
        const val ID = 1
        const val CHANNEL = "voice"
        internal const val MUTE = "de.schatter.android.MUTE"
        internal const val UNMUTE = "de.schatter.android.UNMUTE"
        internal const val LEAVE = "de.schatter.android.LEAVE"
        private const val NAME = 100
    }
}
