package com.rustgram.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.rustgram.app.AppViewModel
import com.rustgram.app.core.AuthUi

@Composable
fun RustgramRoot(vm: AppViewModel) {
    val auth by vm.auth.collectAsStateWithLifecycle()
    val chats by vm.chats.collectAsStateWithLifecycle()
    val chat by vm.chat.collectAsStateWithLifecycle()
    val error by vm.error.collectAsStateWithLifecycle()
    val connection by vm.connection.collectAsStateWithLifecycle()

    val snackbar = remember { SnackbarHostState() }
    LaunchedEffect(error) {
        error?.let {
            snackbar.showSnackbar(it)
            vm.clearError()
        }
    }

    Scaffold(snackbarHost = { SnackbarHost(snackbar) }) { padding ->
        Box(Modifier.fillMaxSize().padding(padding)) {
            when (val a = auth) {
                AuthUi.Loading -> Centered {
                    CircularProgressIndicator()
                    Text(
                        text = connectionLabel(connection),
                        style = MaterialTheme.typography.bodyMedium,
                        modifier = Modifier.padding(top = 16.dp),
                    )
                }

                is AuthUi.Phone, is AuthUi.Code, is AuthUi.Password ->
                    LoginScreen(
                        auth = a,
                        onPhone = vm::submitPhone,
                        onCode = vm::submitCode,
                        onPassword = vm::submitPassword,
                    )

                is AuthUi.Blocked -> Centered {
                    Text(
                        text = a.message,
                        style = MaterialTheme.typography.bodyLarge,
                    )
                }

                AuthUi.Ready -> {
                    val open = chat
                    if (open == null) {
                        ChatListScreen(
                            chats = chats,
                            onOpen = vm::openChat,
                            connection = connectionLabel(connection),
                        )
                    } else {
                        ChatScreen(
                            state = open,
                            onBack = vm::closeChat,
                            onLoadOlder = vm::loadOlder,
                            onLoadNewer = vm::loadNewer,
                            onSearch = vm::search,
                            onClearSearch = vm::clearSearch,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun Centered(content: @Composable () -> Unit) {
    Column(
        modifier = Modifier.fillMaxSize(),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        content()
    }
}

private fun connectionLabel(state: String): String = when (state) {
    "connectionStateReady" -> "Connected"
    "connectionStateConnecting" -> "Connecting…"
    "connectionStateUpdating" -> "Updating…"
    "connectionStateWaitingForNetwork" -> "Waiting for network…"
    else -> "Offline"
}
