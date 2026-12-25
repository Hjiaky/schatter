package de.schatter.android

import android.app.Application

/** Open for the tests, which bring a server with people in it. */
open class SchatterApp : Application() {
    open val state: AppState by lazy { AppState(this) }
}
