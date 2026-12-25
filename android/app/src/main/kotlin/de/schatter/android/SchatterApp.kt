package de.schatter.android

import android.app.Application

class SchatterApp : Application() {
    val state: AppState by lazy { AppState(this) }
}
