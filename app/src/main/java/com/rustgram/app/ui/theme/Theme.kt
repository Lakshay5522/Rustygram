package com.rustgram.app.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

private val Accent = Color(0xFF2F6FED)
private val AccentDark = Color(0xFF8AB0FF)

private val Light = lightColorScheme(
    primary = Accent,
    onPrimary = Color.White,
    surface = Color(0xFFFFFFFF),
    background = Color(0xFFF7F8FA),
)

private val Dark = darkColorScheme(
    primary = AccentDark,
    onPrimary = Color(0xFF0B1B3A),
    surface = Color(0xFF17181C),
    background = Color(0xFF0F1013),
)

@Composable
fun RustgramTheme(
    darkTheme: Boolean = isSystemInDarkTheme(),
    content: @Composable () -> Unit,
) {
    MaterialTheme(
        colorScheme = if (darkTheme) Dark else Light,
        content = content,
    )
}
