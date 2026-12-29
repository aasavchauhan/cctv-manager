package app.cctvmanager

import android.content.Context
import android.content.Intent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.InteractionSource
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** Fills of buttons and marks. Dark text goes on top of it, in both looks. */
val Amber = Color(0xFFF5B83D)
val OnAmber = Color(0xFF221700)

class Colors(val dark: Boolean, val back: Color, val card: Color, val raised: Color, val line: Color, val ink: Color, val soft: Color, val accent: Color, val good: Color, val bad: Color)

private val NIGHT = Colors(true, Color(0xFF0F1113), Color(0xFF191C20), Color(0xFF24282D), Color(0xFF30353B), Color(0xFFEDEFF1), Color(0xFFA3ABB4), Amber, Color(0xFF63CF93), Color(0xFFFF8077))
private val DAY = Colors(false, Color(0xFFF5F4F1), Color(0xFFFFFFFF), Color(0xFFE9E7E1), Color(0xFFD5D2CA), Color(0xFF1A1C1F), Color(0xFF596069), Color(0xFF8F5A00), Color(0xFF19764A), Color(0xFFB9322A))

private val LocalColors = staticCompositionLocalOf { NIGHT }
val Back: Color @Composable @ReadOnlyComposable get() = LocalColors.current.back
val Card: Color @Composable @ReadOnlyComposable get() = LocalColors.current.card
val Raised: Color @Composable @ReadOnlyComposable get() = LocalColors.current.raised
val Line: Color @Composable @ReadOnlyComposable get() = LocalColors.current.line
val Ink: Color @Composable @ReadOnlyComposable get() = LocalColors.current.ink
val Soft: Color @Composable @ReadOnlyComposable get() = LocalColors.current.soft
/** Amber for text and icons. Darker in the light look, where plain amber would be hard to see. */
val Accent: Color @Composable @ReadOnlyComposable get() = LocalColors.current.accent
val Good: Color @Composable @ReadOnlyComposable get() = LocalColors.current.good
val Bad: Color @Composable @ReadOnlyComposable get() = LocalColors.current.bad

@Composable
fun isDark() = when (Model.look) { 1 -> false; 2 -> true; else -> isSystemInDarkTheme() }

/** Video always sits on dark, also in the light look. */
@Composable
fun Night(content: @Composable () -> Unit) = Look(true) { CompositionLocalProvider(LocalContentColor provides Ink, content = content) }

@Composable
fun Look(dark: Boolean = isDark(), content: @Composable () -> Unit) {
    val c = if (dark) NIGHT else DAY
    val scheme = if (dark) darkColorScheme(
        primary = Amber, onPrimary = OnAmber, primaryContainer = Color(0xFF4A3812), onPrimaryContainer = Color(0xFFFFE2A8), secondary = Amber, onSecondary = OnAmber,
        secondaryContainer = Color(0xFF3B3118), onSecondaryContainer = Color(0xFFFFE2A8), background = c.back, onBackground = c.ink, surface = c.back, onSurface = c.ink,
        surfaceVariant = c.raised, onSurfaceVariant = c.soft, surfaceContainerLowest = c.back, surfaceContainerLow = c.card, surfaceContainer = c.card, surfaceContainerHigh = c.raised, surfaceContainerHighest = c.raised,
        outline = Color(0xFF5B636C), outlineVariant = c.line, error = c.bad, onError = Color(0xFF2B0300),
    ) else lightColorScheme(
        primary = c.accent, onPrimary = Color.White, primaryContainer = Color(0xFFFFE2A8), onPrimaryContainer = Color(0xFF3A2700), secondary = c.accent, onSecondary = Color.White,
        secondaryContainer = Color(0xFFFFE9C2), onSecondaryContainer = Color(0xFF3A2700), background = c.back, onBackground = c.ink, surface = c.back, onSurface = c.ink,
        surfaceVariant = c.raised, onSurfaceVariant = c.soft, surfaceContainerLowest = c.card, surfaceContainerLow = c.card, surfaceContainer = c.card, surfaceContainerHigh = c.card, surfaceContainerHighest = c.raised,
        outline = Color(0xFF80868D), outlineVariant = c.line, error = c.bad, onError = Color.White,
    )
    CompositionLocalProvider(LocalColors provides c) { MaterialTheme(scheme, SHAPES, TYPE, content) }
}

/** How long things move, in milliseconds. Leaving is quicker than arriving. */
object Motion {
    const val FAST = 120
    const val NORMAL = 240
    const val SLOW = 360
}

private val SHAPES = Shapes(small = RoundedCornerShape(10.dp), medium = RoundedCornerShape(14.dp), large = RoundedCornerShape(18.dp))

private val TYPE = Typography(
    headlineMedium = TextStyle(fontSize = 28.sp, lineHeight = 34.sp, fontWeight = FontWeight.SemiBold, letterSpacing = (-0.4).sp),
    titleLarge = TextStyle(fontSize = 20.sp, lineHeight = 26.sp, fontWeight = FontWeight.SemiBold, letterSpacing = (-0.2).sp),
    titleMedium = TextStyle(fontSize = 16.sp, lineHeight = 22.sp, fontWeight = FontWeight.SemiBold),
    bodyLarge = TextStyle(fontSize = 16.sp, lineHeight = 23.sp),
    bodyMedium = TextStyle(fontSize = 14.sp, lineHeight = 20.sp),
    labelLarge = TextStyle(fontSize = 15.sp, lineHeight = 20.sp, fontWeight = FontWeight.SemiBold),
    labelMedium = TextStyle(fontSize = 13.sp, lineHeight = 17.sp, fontWeight = FontWeight.Medium),
)

@Composable
fun Title(text: String, modifier: Modifier = Modifier, end: @Composable RowScope.() -> Unit = {}) = Row(modifier.fillMaxWidth().heightIn(min = 60.dp).padding(start = 20.dp, end = 10.dp), verticalAlignment = Alignment.CenterVertically) {
    Text(text, Modifier.weight(1f).semantics { heading() }, style = MaterialTheme.typography.headlineMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
    end()
}

@Composable
fun Group(title: String? = null, modifier: Modifier = Modifier, grows: Boolean = true, content: @Composable ColumnScope.() -> Unit) = Column(modifier.fillMaxWidth()) {
    if (title != null) Text(title, Modifier.padding(start = 4.dp, bottom = 8.dp), color = Soft, style = MaterialTheme.typography.labelMedium)
    Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(Card).then(if (grows) Modifier.animateContentSize() else Modifier), content = content)
}

@Composable
fun RowLine(title: String, sub: String? = null, icon: ImageVector? = null, tint: Color = Soft, onClick: (() -> Unit)? = null, end: @Composable RowScope.() -> Unit = {}) =
    LineOf(if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier, title, sub, icon, tint, end)

/** A row with a switch. The whole row is one control, also for a screen reader. */
@Composable
fun SwitchLine(title: String, sub: String? = null, icon: ImageVector? = null, on: Boolean, onChange: (Boolean) -> Unit) =
    LineOf(Modifier.toggleable(on, role = Role.Switch, onValueChange = onChange), title, sub, icon, Soft) { Switch(on, null) }

@Composable
private fun LineOf(touch: Modifier, title: String, sub: String?, icon: ImageVector?, tint: Color, end: @Composable RowScope.() -> Unit) = Row(
    Modifier.fillMaxWidth().then(touch).heightIn(min = 60.dp).padding(horizontal = 16.dp, vertical = 10.dp),
    verticalAlignment = Alignment.CenterVertically,
) {
    if (icon != null) { Icon(icon, null, Modifier.size(24.dp), tint); Spacer(Modifier.width(16.dp)) }
    Column(Modifier.weight(1f)) {
        Text(title, style = MaterialTheme.typography.bodyLarge)
        if (sub != null) Text(sub, color = Soft, style = MaterialTheme.typography.bodyMedium)
    }
    Spacer(Modifier.width(8.dp))
    end()
}

/** Gives way a little under the finger. */
@Composable
fun Modifier.bounce(touch: InteractionSource, by: Float = .97f): Modifier {
    val down by touch.collectIsPressedAsState()
    val size by animateFloatAsState(if (down) by else 1f, spring(stiffness = 700f), label = "press")
    return graphicsLayer { scaleX = size; scaleY = size }
}

/** A soft light that wanders over an empty place while something loads. */
@Composable
fun Modifier.shimmer(): Modifier {
    val at by rememberInfiniteTransition(label = "shimmer").animateFloat(-1f, 2f, infiniteRepeatable(tween(1500, easing = LinearEasing)), label = "shimmer")
    val light = Ink.copy(alpha = .07f)
    return drawBehind { drawRect(Brush.linearGradient(listOf(Color.Transparent, light, Color.Transparent), Offset(size.width * at, 0f), Offset(size.width * (at + .7f), size.height))) }
}

/** A choice between a few things. The mark slides to the new one. */
@Composable
fun Choices(options: List<String>, chosen: Int, modifier: Modifier = Modifier, enabled: Boolean = true, onChoose: (Int) -> Unit) {
    val at by animateFloatAsState(chosen.coerceAtLeast(0).toFloat(), spring(.82f, 500f), label = "choice")
    val edge = Accent // in the light look amber alone is hard to tell from the background
    Row(modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(Raised).padding(3.dp).drawBehind {
        if (chosen < 0) return@drawBehind
        val gap = 3.dp.toPx()
        val w = (size.width - gap * (options.size - 1)) / options.size
        val x = at * (w + gap)
        val start = Offset(if (layoutDirection == LayoutDirection.Rtl) size.width - w - x else x, 0f)
        drawRoundRect(Amber, start, Size(w, size.height), CornerRadius(10.dp.toPx()))
        drawRoundRect(edge, start, Size(w, size.height), CornerRadius(10.dp.toPx()), Stroke(1.5.dp.toPx()))
    }, Arrangement.spacedBy(3.dp)) {
        options.forEachIndexed { i, o ->
            val ink by animateColorAsState(if (i == chosen) OnAmber else Ink, label = "text")
            Box(
                Modifier.weight(1f).clip(RoundedCornerShape(10.dp)).clickable(enabled) { onChoose(i) }
                    .semantics { role = Role.RadioButton; selected = i == chosen }.heightIn(min = 44.dp).padding(horizontal = 6.dp),
                Alignment.Center,
            ) { Text(o, color = ink, style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.Ellipsis) }
        }
    }
}

@Composable
fun Chip(text: String, on: Boolean, modifier: Modifier = Modifier, onClick: () -> Unit) {
    val fill by animateColorAsState(if (on) Amber else Card, label = "chip")
    val edge by animateColorAsState(if (on) Accent else Line, label = "chip")
    val ink by animateColorAsState(if (on) OnAmber else Ink, label = "chip")
    Box(
        modifier.clip(CircleShape).background(fill).border(if (on) 1.5.dp else 1.dp, edge, CircleShape).clickable(onClick = onClick).semantics { role = Role.Tab; selected = on }.heightIn(min = 44.dp).padding(horizontal = 18.dp),
        Alignment.Center,
    ) { Text(text, color = ink, style = MaterialTheme.typography.labelLarge, maxLines = 1) }
}

@Composable
fun Big(text: String, modifier: Modifier = Modifier, enabled: Boolean = true, busy: Boolean = false, quiet: Boolean = false, onClick: () -> Unit) {
    val touch = remember { MutableInteractionSource() }
    val (fill, ink) = if (quiet) Raised to Ink else Amber to OnAmber
    Button(
        onClick, modifier.bounce(touch).heightIn(min = 52.dp), enabled && !busy, RoundedCornerShape(14.dp),
        // A busy button keeps its colours, so that its words stay easy to read.
        if (busy) ButtonDefaults.buttonColors(containerColor = fill, contentColor = ink, disabledContainerColor = fill, disabledContentColor = ink) else ButtonDefaults.buttonColors(containerColor = fill, contentColor = ink),
        interactionSource = touch,
    ) {
        AnimatedVisibility(busy) { CircularProgressIndicator(Modifier.padding(end = 10.dp).size(18.dp), ink, 2.dp) }
        Text(text, style = MaterialTheme.typography.labelLarge)
    }
}

/** Nothing here yet, and what to do about it. */
@Composable
fun Empty(icon: ImageVector, title: String, text: String, button: String? = null, onClick: () -> Unit = {}) = Column(Modifier.fillMaxWidth().padding(horizontal = 32.dp, vertical = 56.dp), horizontalAlignment = Alignment.CenterHorizontally) {
    Icon(icon, null, Modifier.size(44.dp), Accent)
    Spacer(Modifier.height(18.dp))
    Text(title, style = MaterialTheme.typography.titleLarge, textAlign = TextAlign.Center)
    Spacer(Modifier.height(8.dp))
    Text(text, color = Soft, style = MaterialTheme.typography.bodyLarge, textAlign = TextAlign.Center)
    if (button != null) { Spacer(Modifier.height(24.dp)); Big(button, onClick = onClick) }
}

@Composable
fun Note(text: String, modifier: Modifier = Modifier, color: Color = Accent, icon: ImageVector? = null, onClick: (() -> Unit)? = null) = Row(
    // Problems are read out by a screen reader when they appear.
    modifier.fillMaxWidth().then(if (color == Bad) Modifier.semantics { liveRegion = LiveRegionMode.Polite } else Modifier).clip(RoundedCornerShape(14.dp)).background(color.copy(alpha = .12f)).then(if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier).padding(14.dp),
    verticalAlignment = Alignment.CenterVertically,
) {
    if (icon != null) { Icon(icon, null, Modifier.size(22.dp), color); Spacer(Modifier.width(12.dp)) }
    Text(text, color = Ink, style = MaterialTheme.typography.bodyMedium)
}

@Composable
fun Ask(title: String, text: String, yes: String, danger: Boolean = false, onNo: () -> Unit, onYes: () -> Unit) = AlertDialog(
    onNo, { TextButton({ onNo(); onYes() }) { Text(yes, color = if (danger) Bad else Accent) } }, dismissButton = { TextButton(onNo) { Text("Cancel", color = Ink) } },
    title = { Text(title, style = MaterialTheme.typography.titleLarge) }, text = { Text(text, color = Soft) }, containerColor = Raised,
)

@Composable
fun Tick() = Icon(Icons.Rounded.Check, null, Modifier.size(22.dp), Good)

/** Opens another app, or says that there is none for this. */
fun Context.open(i: Intent) {
    runCatching { startActivity(i) }.onFailure { Model.message = "Your phone has no app for this." }
}

fun length(seconds: Int) = when {
    seconds < 60 -> "$seconds s"
    seconds < 3600 -> "${seconds / 60} min" + if (seconds % 60 > 0 && seconds < 600) " ${seconds % 60} s" else ""
    else -> "${seconds / 3600} h ${seconds % 3600 / 60} min"
}
