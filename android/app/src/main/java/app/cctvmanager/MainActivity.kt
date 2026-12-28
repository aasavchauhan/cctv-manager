package app.cctvmanager

import android.content.Intent
import android.graphics.Color as AndroidColor
import android.os.Bundle
import android.os.SystemClock
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Group
import androidx.compose.material.icons.rounded.History
import androidx.compose.material.icons.rounded.Home
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material.icons.rounded.Videocam
import androidx.compose.material3.Icon
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.Snackbar
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.core.view.WindowCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.filterNotNull

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (savedInstanceState == null) read(intent)
        enableEdgeToEdge(SystemBarStyle.dark(AndroidColor.TRANSPARENT), SystemBarStyle.dark(AndroidColor.TRANSPARENT))
        setContent {
            // Pictures from a locked app do not belong in the list of recent apps either.
            LaunchedEffect(Model.locked) { if (Model.locked) window.addFlags(WindowManager.LayoutParams.FLAG_SECURE) else window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE) }
            val dark = isDark() || onVideo
            SideEffect { WindowCompat.getInsetsController(window, window.decorView).apply { isAppearanceLightStatusBars = !dark; isAppearanceLightNavigationBars = !dark } }
            Look { Surface(Modifier.fillMaxSize(), color = Back) { if (Model.locked && !open) LockScreen { open = true } else Main() } }
        }
    }

    private var open by mutableStateOf(false)
    private var left = 0L

    override fun onStop() {
        super.onStop()
        left = SystemClock.elapsedRealtime()
    }

    override fun onStart() {
        super.onStart()
        if (left > 0 && SystemClock.elapsedRealtime() - left > 60_000) open = false
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        read(intent)
    }

    private fun read(i: Intent?) {
        val link = i?.takeIf { it.action == Intent.ACTION_VIEW }?.dataString ?: return
        Model.invite = Invite.read(link)
        if (Model.invite == null) Model.message = "This invite link is not complete."
        i.data = null
    }
}

/** Screens that open on top of the three main ones. */
sealed interface Page {
    data class Watch(val device: String, val channel: Int) : Page
    data class Settings(val device: String) : Page
    data object Add : Page
    data object Help : Page
    data object Credits : Page
}

private enum class Start { Welcome, Tabs }

private const val HOME = 0
private const val LIVE = 1
private const val RECORDINGS = 2
private const val FAMILY = 3

@Composable
fun Main() {
    var tab by remember { mutableIntStateOf(0) }
    var welcome by remember { mutableStateOf(Model.devices.isEmpty()) }
    var page by remember { mutableStateOf<Page?>(null) }
    var helpFromStart by remember { mutableStateOf(false) }
    val snack = remember { SnackbarHostState() }
    val life = LocalLifecycleOwner.current

    // Keep an eye on which cameras answer, only while the app is open.
    LaunchedEffect(Model.network, Model.devices.size) {
        life.repeatOnLifecycle(Lifecycle.State.STARTED) { while (true) { Model.check(); delay(if (Model.devices.any { Model.up[it.id] == false }) 5_000 else 15_000) } }
    }
    // Not keyed by the message: clearing it would then stop the effect that is showing it.
    LaunchedEffect(Unit) { snapshotFlow { Model.message }.filterNotNull().collectLatest { Model.message = null; snack.showSnackbar(it) } }

    // The last camera was removed: start again from the beginning.
    LaunchedEffect(Model.devices.isEmpty()) { if (Model.devices.isEmpty() && !helpFromStart) { welcome = true; page = null; tab = 0 } }

    val places = rememberSaveableStateHolder()
    val screen: Any = Model.invite ?: if (welcome) Start.Welcome else page ?: Start.Tabs
    Box(Modifier.fillMaxSize()) {
        AnimatedContent(screen, Modifier.fillMaxSize(), {
            val deeper = targetState is Page || targetState is Invite
            if (deeper) (slideInHorizontally(tween(320, easing = FastOutSlowInEasing)) { it / 5 } + fadeIn(tween(220))) togetherWith fadeOut(tween(160))
            else fadeIn(tween(240)) togetherWith (slideOutHorizontally(tween(260, easing = FastOutSlowInEasing)) { it / 5 } + fadeOut(tween(180)))
        }, label = "screen") { s ->
            val d = when (s) { is Page.Watch -> Model.devices.firstOrNull { it.id == s.device }; is Page.Settings -> Model.devices.firstOrNull { it.id == s.device }; else -> null }
            when (s) {
                is Invite -> Join(s, { Model.invite = null; welcome = false; page = null; tab = 0 }) { Model.invite = null }
                Start.Welcome -> Welcome({ welcome = false; tab = FAMILY }, { page = Page.Help; welcome = false; helpFromStart = true }) { welcome = false }
                is Page.Watch -> {
                    BackHandler { page = null }
                    // The camera can be gone, or the recorder can have fewer of them now.
                    if (d != null && s.channel in d.channels.indices) Night { WatchScreen(d, s.channel, { page = null }, { page = Page.Settings(d.id) }) } else LaunchedEffect(Unit) { page = null }
                }
                is Page.Settings -> {
                    BackHandler { page = null }
                    if (d != null) SettingsScreen(d) { page = null } else LaunchedEffect(Unit) { page = null }
                }
                Page.Add -> {
                    BackHandler { page = null }
                    AddScreen { page = null }
                }
                Page.Help -> HelpScreen { page = null; if (helpFromStart) { helpFromStart = false; welcome = Model.devices.isEmpty() } }
                Page.Credits -> CreditsScreen { page = null }
                else -> places.SaveableStateProvider("tabs") {
                    BackHandler(tab != 0 && Model.devices.isNotEmpty()) { tab = 0 }
                    Column(Modifier.fillMaxSize()) {
                        AnimatedContent(tab, Modifier.weight(1f), { (fadeIn(tween(200, 60)) + scaleIn(tween(240, 60), .985f)) togetherWith fadeOut(tween(90)) }, label = "tab") { t ->
                            places.SaveableStateProvider("tab$t") {
                                when (t) {
                                    HOME -> HomeScreen({ tab = LIVE }, { d, c -> page = Page.Watch(d.id, c) }, { tab = RECORDINGS }, { tab = FAMILY }, { page = Page.Add }, { page = Page.Help })
                                    LIVE -> LiveScreen({ d, c -> page = Page.Watch(d.id, c) }, { page = Page.Settings(it.id) }, { page = Page.Add }, { page = Page.Help })
                                    RECORDINGS -> RecordingsScreen { page = Page.Add }
                                    FAMILY -> FamilyScreen { page = Page.Add }
                                    else -> ProfileScreen({ page = Page.Settings(it.id) }, { page = Page.Add }, { page = it })
                                }
                            }
                        }
                        NavigationBar(containerColor = Card, tonalElevation = 0.dp) {
                            listOf("Home" to Icons.Rounded.Home, "Live" to Icons.Rounded.Videocam, "Recordings" to Icons.Rounded.History, "Family" to Icons.Rounded.Group, "Settings" to Icons.Rounded.Settings).forEachIndexed { i, (name, icon) ->
                                NavigationBarItem(tab == i, { tab = i }, { Icon(icon, null) }, label = { Text(name, maxLines = 1, softWrap = false) },
                                    colors = NavigationBarItemDefaults.colors(selectedIconColor = OnAmber, selectedTextColor = Ink, indicatorColor = Amber, unselectedIconColor = Soft, unselectedTextColor = Soft))
                            }
                        }
                    }
                }
            }
        }
        SnackbarHost(snack, Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(bottom = if (page == null) 84.dp else 96.dp)) { Night { Snackbar(it, containerColor = Raised, contentColor = Ink) } }
    }
}
