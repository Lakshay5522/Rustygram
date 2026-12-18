package com.rustgram.app

import android.app.Application
import com.rustgram.app.core.CoreService

/**
 * Deliberately thin. The native core is started from [MainActivity] rather than
 * here so that process start-up is not spent opening TDLib's databases before
 * the first frame is drawn; `Application.onCreate` blocking is the classic
 * cause of a slow cold start in messaging clients.
 */
class RustgramApp : Application() {

    lateinit var core: CoreService
        private set

    override fun onCreate() {
        super.onCreate()
        core = CoreService(this)
    }
}
