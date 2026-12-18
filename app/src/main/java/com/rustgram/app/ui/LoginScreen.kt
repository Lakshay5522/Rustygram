package com.rustgram.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import com.rustgram.app.core.AuthUi

/**
 * One screen for the whole sign-in state machine: the core emits the current
 * step, the UI renders that step. No navigation graph is involved, which is why
 * a code or password prompt appears the instant Telegram asks for it.
 */
@Composable
fun LoginScreen(
    auth: AuthUi,
    onPhone: (String) -> Unit,
    onCode: (String) -> Unit,
    onPassword: (String) -> Unit,
) {
    var value by remember(auth) { mutableStateOf("") }

    val title = when (auth) {
        is AuthUi.Phone -> "Your phone number"
        is AuthUi.Code -> "Enter the code"
        is AuthUi.Password -> "Two-step password"
        else -> ""
    }
    val hint = when (auth) {
        is AuthUi.Phone -> "+91 98765 43210"
        is AuthUi.Code -> "12345"
        is AuthUi.Password -> "Password"
        else -> ""
    }
    val subtitle = when (auth) {
        is AuthUi.Code -> when (auth.via) {
            "codeTypeSms" -> "Sent by SMS"
            "codeTypeCall" -> "You will receive a call"
            "codeTypeFlashCall" -> "Confirm the flash call"
            "codeTypeFragment" -> "Check your Telegram app"
            else -> "Sent by Telegram"
        }
        is AuthUi.Password -> "Your account has two-step verification enabled"
        else -> "Rustgram signs in with the official Telegram API"
    }
    val keyboard = when (auth) {
        is AuthUi.Code -> KeyboardType.Number
        is AuthUi.Password -> KeyboardType.Password
        else -> KeyboardType.Phone
    }
    val action = when (auth) {
        is AuthUi.Phone -> "Continue"
        is AuthUi.Code -> "Sign in"
        is AuthUi.Password -> "Sign in"
        else -> "Continue"
    }

    fun submit() {
        val trimmed = value.trim()
        if (trimmed.isEmpty()) return
        when (auth) {
            is AuthUi.Phone -> onPhone(trimmed)
            is AuthUi.Code -> onCode(trimmed)
            is AuthUi.Password -> onPassword(trimmed)
            else -> Unit
        }
        value = ""
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .padding(horizontal = 28.dp, vertical = 48.dp),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(text = "Rustgram", style = MaterialTheme.typography.headlineMedium)
        Spacer(Modifier.height(8.dp))
        Text(
            text = subtitle,
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Spacer(Modifier.height(32.dp))
        Text(
            text = title,
            style = MaterialTheme.typography.titleMedium,
            modifier = Modifier.fillMaxWidth(),
        )
        Spacer(Modifier.height(12.dp))
        OutlinedTextField(
            value = value,
            onValueChange = { value = it },
            placeholder = { Text(hint) },
            singleLine = true,
            visualTransformation =
                if (auth is AuthUi.Password) PasswordVisualTransformation()
                else androidx.compose.ui.text.input.VisualTransformation.None,
            keyboardOptions = KeyboardOptions(
                keyboardType = keyboard,
                imeAction = ImeAction.Done,
            ),
            modifier = Modifier.fillMaxWidth(),
        )
        Spacer(Modifier.height(20.dp))
        Button(
            onClick = { submit() },
            enabled = value.isNotBlank(),
            modifier = Modifier.fillMaxWidth(),
        ) {
            Text(action)
        }
    }
}
