package com.rustgram.app

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.lifecycle.viewmodel.compose.viewModel
import com.rustgram.app.ui.RustgramRoot
import com.rustgram.app.ui.theme.RustgramTheme
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()

        val app = application as RustgramApp
        val vm: AppViewModel = viewModel(factory = AppViewModel.factory(app.core))

        setContent {
            RustgramTheme {
                RustgramRoot(vm)
            }
        }

        // Start the core off the main thread, after the first composition is
        // scheduled, so TDLib's database open never lands on the critical path
        // of the first frame.
        CoroutineScope(Dispatchers.IO).launch { app.core.start() }
    }
}
