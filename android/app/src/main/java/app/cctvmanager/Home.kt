package app.cctvmanager

import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.Image
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Group
import androidx.compose.material.icons.rounded.History
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Videocam
import androidx.compose.material.icons.rounded.WifiOff
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import java.time.LocalTime
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** How long ago, in words. */
fun since(time: Long, now: Long): String {
    val m = ((now - time) / 60_000).coerceAtLeast(0)
    return when {
        m < 1 -> "Just now"
        m < 60 -> "$m min ago"
        m < 24 * 60 -> "${m / 60} h ago"
        m < 48 * 60 -> "Yesterday"
        else -> "${m / 1440} days ago"
    }
}

/** What is wrong when no camera answers, and what to do about it. */
@Composable
fun Trouble(modifier: Modifier = Modifier, onHelp: () -> Unit) = Column(modifier, Arrangement.spacedBy(10.dp)) {
    val moved = Model.devices.firstNotNullOfOrNull { d -> Model.movedTo[d.id]?.takeIf { Model.up[d.id] == false }?.let { d to it } }
    // Search by itself only where the cameras could be. On other people's Wi-Fi the app does not ask around unless somebody wants it to.
    val home = Model.devices.any { !it.guest && Model.near[it.id] == true }
    LaunchedEffect(Model.network, home) { if (Model.onWifi && home) Model.search() }
    if (moved != null) Note("${moved.first.name} has a new address, ${moved.second}. Tap here to use it.", icon = Icons.Rounded.Refresh) { Model.moved(moved.first, moved.second); Model.scope.launch { Model.check() } }
    else Note(when {
        !Model.onWifi && !Model.onVpn -> "You are not on Wi-Fi. Join the camera Wi-Fi, or turn on your VPN when you are away."
        Model.onWifi && Model.onVpn -> "No camera answers, and a VPN is on. If your cameras are here with you, turn it off and try again."
        Model.devices.all { it.guest } -> "These cameras answer only on the owner's Wi-Fi, or through a VPN to it. Tap for help."
        else -> "No camera answers. Is this the right Wi-Fi, and is the recorder switched on? Tap for help."
    }, icon = Icons.Rounded.WifiOff, onClick = onHelp)
    if (moved == null && Model.onWifi && !home) Big(if (Model.searching) "Searching" else "Search this Wi-Fi", Modifier.fillMaxWidth(), busy = Model.searching, quiet = true) {
        Model.scope.launch { Model.search(); if (Model.movedTo.isEmpty()) Model.message = "Your cameras were not found on this Wi-Fi." }
    }
}

/** The first page. It shows still pictures only: nothing streams until the user asks for it. */
@Composable
fun HomeScreen(onLive: () -> Unit, onWatch: (Device, Int) -> Unit, onRecordings: () -> Unit, onFamily: () -> Unit, onAdd: () -> Unit, onHelp: () -> Unit) {
    val shown = Model.devices.filter { it.live }.flatMap { d -> d.channels.indices.map { d to it } }
    val ready = shown.count { Model.up[it.first.id] == true }
    val checking = Model.devices.any { Model.up[it.id] == null }
    val away = Model.devices.isNotEmpty() && Model.devices.all { Model.up[it.id] == false }
    val refused = Model.devices.firstOrNull { Model.refused[it.id] != null }
    val lost = if (away) emptyList() else Model.devices.filter { it.live && Model.up[it.id] == false && it != refused }
    var signIn by remember { mutableStateOf<Device?>(null) }
    signIn?.let { d -> SignIn(d.ip, d.xaddr, d.model, emptyList(), d) { signIn = null } }
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(Unit) { while (true) { now = System.currentTimeMillis(); delay(30_000) } }

    Column(Modifier.fillMaxSize().statusBarsPadding().verticalScroll(rememberScrollState())) {
        val hello = when (LocalTime.now().hour) { in 5..11 -> "Good morning"; in 12..16 -> "Good afternoon"; else -> "Good evening" }
        Title(if (Model.myName.isBlank()) hello else "$hello, ${Model.myName.trim().substringBefore(' ')}")
        Column(Modifier.padding(horizontal = 16.dp).padding(bottom = 24.dp), Arrangement.spacedBy(20.dp)) {
            if (shown.isEmpty()) Empty(Icons.Rounded.Videocam, "No cameras yet", "Connect your phone to the same Wi-Fi as your cameras. The app finds them for you.", "Find my cameras", onAdd)
            else {
                Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(20.dp)).background(Card).animateContentSize().padding(18.dp), Arrangement.spacedBy(16.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Box(Modifier.size(12.dp).clip(CircleShape).background(if (refused != null) Bad else if (ready > 0) Good else Soft))
                        Text(
                            when {
                                refused != null -> if (refused.guest && Model.refused[refused.id] == "login") "${refused.name}: your invite does not work any more" else if (Model.refused[refused.id] == "changed") "${refused.name} looks like another device" else "${refused.name} needs its password again"
                                away -> "Your cameras are out of reach"
                                checking && ready == 0 -> "Looking for your cameras"
                                ready == shown.size -> if (ready == 1) "Your camera is ready" else "All $ready cameras are ready"
                                else -> "$ready of ${shown.size} cameras are ready"
                            }, Modifier.padding(start = 12.dp), style = MaterialTheme.typography.titleMedium)
                    }
                    if (refused != null) Big(if (refused.guest) "What now?" else if (Model.refused[refused.id] == "changed") "Look into it" else "Sign in", Modifier.fillMaxWidth()) { signIn = refused }
                    if (lost.isNotEmpty()) Text("Not answering: ${lost.joinToString { it.name }}", color = Soft, style = MaterialTheme.typography.bodyMedium)
                    if (if (refused == null) !away else ready > 0) Big("Watch live", Modifier.fillMaxWidth(), quiet = refused != null, onClick = onLive)
                    if (away || lost.isNotEmpty()) Big(if (Model.retrying) "Trying again" else "Try again", Modifier.fillMaxWidth(), busy = Model.retrying, quiet = !away) { Model.retry() }
                }
                if (away) Trouble(onHelp = onHelp)
                val wide = LocalConfiguration.current.screenWidthDp >= 600
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    shown.chunked(if (shown.size == 1) 1 else if (wide) 4 else 2).forEach { row ->
                        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                            row.forEach { (d, c) -> Still(d, c, now, d in lost, Modifier.weight(1f)) { onWatch(d, c) } }
                            if (shown.size > 1) repeat((if (wide) 4 else 2) - row.size) { Spacer(Modifier.weight(1f)) }
                        }
                    }
                }
                Group {
                    if (Model.devices.any { it.recorder }) RowLine("Old recordings", "Pick a day and watch it", Icons.Rounded.History, Accent, onRecordings)
                    Model.devices.firstOrNull { it.recorder && !it.guest }?.let { d ->
                        LaunchedEffect(d.id, Model.up[d.id]) { if (Model.up[d.id] == true) runCatching { People.refresh(d) } }
                        RowLine("Family", "Share the cameras with people at home", Icons.Rounded.Group, Accent, onFamily)
                    }
                }
            }
        }
    }
}

/** The last picture of one camera, and how old it is. */
@Composable
private fun Still(d: Device, channel: Int, now: Long, lost: Boolean, modifier: Modifier, onClick: () -> Unit) {
    val key = "${d.id}-$channel"
    val touch = remember { MutableInteractionSource() }
    LaunchedEffect(key) { Model.thumb(key) }
    val picture = Model.thumbs[key]
    Column(modifier.bounce(touch).clip(RoundedCornerShape(16.dp)).background(Card).clickable(touch, LocalIndication.current, onClickLabel = "Watch ${d.title(channel)}", onClick = onClick)) {
        Night {
            Box(Modifier.fillMaxWidth().aspectRatio(16 / 9f).background(Raised), Alignment.Center) {
                if (picture != null) Image(picture.asImageBitmap(), null, Modifier.matchParentSize(), contentScale = ContentScale.Crop)
                else Icon(Icons.Rounded.Videocam, null, Modifier.size(28.dp), Soft)
            }
        }
        Column(Modifier.padding(horizontal = 12.dp, vertical = 10.dp)) {
            Text(d.title(channel), style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(if (lost) "Not answering" else Model.thumbTimes[key]?.let { since(it, now) } ?: "Tap to watch", color = if (lost) Bad else Soft, style = MaterialTheme.typography.labelMedium, maxLines = 1)
        }
    }
}
