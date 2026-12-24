package pt.davidpires.caviar.ui.theme

import android.os.Build
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import pt.davidpires.caviar.data.auth.ThemePreference

// The web UI's palette, for Android versions without dynamic colour.
private val DarkColors = darkColorScheme(
    primary = Color(0xFF61AFEF),
    onPrimary = Color(0xFF0B2239),
    primaryContainer = Color(0xFF1F4466),
    onPrimaryContainer = Color(0xFFD3E8FB),
    secondary = Color(0xFF56B6C2),
    onSecondary = Color(0xFF06292D),
    secondaryContainer = Color(0xFF323842),
    onSecondaryContainer = Color(0xFFDCDFE4),
    background = Color(0xFF1E222A),
    onBackground = Color(0xFFDCDFE4),
    surface = Color(0xFF1E222A),
    onSurface = Color(0xFFDCDFE4),
    surfaceVariant = Color(0xFF2C313C),
    onSurfaceVariant = Color(0xFFABB2BF),
    surfaceContainerLowest = Color(0xFF1A1D24),
    surfaceContainerLow = Color(0xFF21252B),
    surfaceContainer = Color(0xFF282C34),
    surfaceContainerHigh = Color(0xFF2C313C),
    surfaceContainerHighest = Color(0xFF323842),
    outline = Color(0xFF7F848E),
    outlineVariant = Color(0xFF383E4A),
    error = Color(0xFFF0868E),
    onError = Color(0xFF3B0A0E),
    errorContainer = Color(0xFF5A2329),
    onErrorContainer = Color(0xFFFFDADC),
)

private val LightColors = lightColorScheme(
    primary = Color(0xFF2F62CF),
    onPrimary = Color.White,
    primaryContainer = Color(0xFFDCE6FD),
    onPrimaryContainer = Color(0xFF0F2A66),
    secondary = Color(0xFF01678F),
    secondaryContainer = Color(0xFFE5E5E6),
    onSecondaryContainer = Color(0xFF202227),
    background = Color.White,
    onBackground = Color(0xFF202227),
    surface = Color.White,
    onSurface = Color(0xFF202227),
    surfaceVariant = Color(0xFFF0F0F1),
    onSurfaceVariant = Color(0xFF50535C),
    surfaceContainerLow = Color(0xFFFAFAFA),
    surfaceContainer = Color(0xFFF5F5F6),
    surfaceContainerHigh = Color(0xFFF0F0F1),
    surfaceContainerHighest = Color(0xFFE5E5E6),
    outline = Color(0xFF696C77),
    outlineVariant = Color(0xFFDBDBDC),
    error = Color(0xFFC0362C),
    errorContainer = Color(0xFFFCE1DF),
    onErrorContainer = Color(0xFF5C130D),
)

/** Text colours for states Material has no role for. */
@Immutable
data class StatusColors(val good: Color, val warning: Color, val bad: Color, val info: Color, val neutral: Color)

private val DarkStatus = StatusColors(
    good = Color(0xFF98C379),
    warning = Color(0xFFE5C07B),
    bad = Color(0xFFF0868E),
    info = Color(0xFF7DBDF2),
    neutral = Color(0xFFABB2BF),
)
private val LightStatus = StatusColors(
    good = Color(0xFF2E7031),
    warning = Color(0xFF8A5D00),
    bad = Color(0xFFB3261E),
    info = Color(0xFF2857B8),
    neutral = Color(0xFF50535C),
)

val LocalStatusColors = staticCompositionLocalOf { DarkStatus }

@Composable
fun ThemePreference.isDark(): Boolean = when (this) {
    ThemePreference.System -> isSystemInDarkTheme()
    ThemePreference.Light -> false
    ThemePreference.Dark -> true
}

@Composable
fun CaviarTheme(dark: Boolean, content: @Composable () -> Unit) {
    val colors = when {
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.S -> {
            val context = LocalContext.current
            if (dark) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
        }
        dark -> DarkColors
        else -> LightColors
    }
    CompositionLocalProvider(LocalStatusColors provides if (dark) DarkStatus else LightStatus) {
        MaterialTheme(colorScheme = colors, content = content)
    }
}
