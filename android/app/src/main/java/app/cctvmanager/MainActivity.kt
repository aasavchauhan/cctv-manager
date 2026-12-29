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
import androidx.compose.foundation.text.TextAutoSize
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
import androidx.compose.material3.SnackbarDuration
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
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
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
        val kept = savedInstanceState?.getString("invite")
        if (kept != null) Model.invite = Model.invite ?: Invite.read(kept)
        // Not again when the app is opened from the list of recent apps.
        else if (savedInstanceState == null && intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0) read(intent)
        enableEdgeToEdge(SystemBarStyle.dark(AndroidColor.TRANSPARENT), SystemBarStyle.dark(AndroidColor.TRANSPARENT))
        setContent {
            // Pictures from a locked app do not belong in the list of recent apps either.
            LaunchedEffect(Model.locked) { if (Model.locked) window.addFlags(WindowManager.LayoutParams.FLAG_SECURE) else window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE) }
            val dark = isDark() || onVideo
            SideEffect { WindowCompat.getInsetsController(window, window.decorView).apply { isAppearanceLightStatusBars = !dark; isAppearanceLightNavigationBars = !dark } }
            Look { Surface(Modifier.fillMaxSize(), color = Back) { if (Model.locked && !open) LockScreen { open = true } else Main() } }
        }
    }

    /** An invite that is on screen survives when Android clears the app in the background. The code is not kept. */
    override fun onSaveInstanceState(out: Bundle) {
        super.onSaveInstanceState(out)
        Model.invite?.let { out.putString("invite", it.link) }
    }

    /** Nobody has to unlock an app that was not locked, also right after switching the lock on. */
    private var open by mutableStateOf(!Model.locked)
    private var left = 0L

    override fun onStop() {
        super.onStop()
        left = SystemClock.elapsedRealtime()
    }

    override fun onStart() {
        super.onStart()
        if (left > 0 && SystemClock.elapsedRealtime() - left > 60_000) open = !Model.locked
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        read(intent)
    }

    private fun read(i: Intent?) {
        val link = i?.takeIf { it.action == Intent.ACTION_VIEW }?.dataString ?: return
        Model.invite = Invite.read(link)
        if (Model.invite == null) Model.message = "This invite could not be read. Copy the whole link, and check that you have the newest version of the app."
        i.data = null
    }
}

/** Screens that open on top of the three main ones. */
sealed interface Page {
    data class Watch(val device: String, val channel: Int) : Page
    data class Settings(val device: String, val channel: Int = 0) : Page
    data object Add : Page
    data object Help : Page
    data object Credits : Page
}

private enum class Start { Welcome, Tabs }

private const val HOME = 0
private const val LIVE = 1
private const val RECORDINGS = 2
private const val FAMILY = 3

/** How deep a screen lies. Going deeper moves one way, coming back the other. */
private fun depth(screen: Any?) = when (screen) { Start.Welcome -> 0; Start.Tabs -> 1; is Page.Settings -> 3; is Invite -> 4; else -> 2 }

@Composable
fun Main() {
    var tab by rememberSaveable { mutableIntStateOf(0) }
    var step by rememberSaveable { mutableIntStateOf(0) }
    var welcome by remember { mutableStateOf(Model.devices.isEmpty()) }
    var page by remember { mutableStateOf<Page?>(null) }
    var before by remember { mutableStateOf<Page?>(null) }
    fun back() { page = before; before = null }
    var helpFromStart by remember { mutableStateOf(false) }
    val snack = remember { SnackbarHostState() }
    val life = LocalLifecycleOwner.current

    // Keep an eye on which cameras answer, only while the app is open.
    LaunchedEffect(Model.network, Model.devices.size) {
        life.repeatOnLifecycle(Lifecycle.State.STARTED) { while (true) { Model.check(); delay(if (Model.devices.any { Model.up[it.id] == false }) 5_000 else 15_000) } }
    }
    // Not keyed by the message: clearing it would then stop the effect that is showing it.
    LaunchedEffect(Unit) { snapshotFlow { Model.message }.filterNotNull().collectLatest { Model.message = null; snack.showSnackbar(it, duration = if (it.length > 40) SnackbarDuration.Long else SnackbarDuration.Short) } }

    // The last camera was removed: start again from the beginning.
    LaunchedEffect(Model.devices.isEmpty()) { if (Model.devices.isEmpty() && !helpFromStart) { welcome = true; page = null; before = null; tab = 0; step = 0 } }

    val places = rememberSaveableStateHolder()
    val screen: Any = Model.invite ?: if (welcome) Start.Welcome else page ?: Start.Tabs
    Box(Modifier.fillMaxSize()) {
        AnimatedContent(screen, Modifier.fillMaxSize(), {
            if (depth(targetState) > depth(initialState)) (slideInHorizontally(tween(Motion.NORMAL, easing = FastOutSlowInEasing)) { it / 5 } + fadeIn(tween(Motion.NORMAL))) togetherWith fadeOut(tween(Motion.FAST))
            else fadeIn(tween(Motion.NORMAL)) togetherWith (slideOutHorizontally(tween(Motion.NORMAL, easing = FastOutSlowInEasing)) { it / 5 } + fadeOut(tween(Motion.FAST)))
        }, label = "screen") { s ->
            val d = when (s) { is Page.Watch -> Model.devices.firstOrNull { it.id == s.device }; is Page.Settings -> Model.devices.firstOrNull { it.id == s.device }; else -> null }
            when (s) {
                is Invite -> Join(s, { Model.invite = null; welcome = false; page = null; before = null; tab = 0; step = 0 }) { Model.invite = null }
                Start.Welcome -> Welcome(step, { step = it }, { welcome = false; step = 0; tab = FAMILY }, { page = Page.Help; welcome = false; helpFromStart = true }) { welcome = false; step = 0 }
                is Page.Watch -> {
                    BackHandler { page = null }
                    // The camera can be gone, or the recorder can have fewer of them now.
                    if (d != null && s.channel in d.channels.indices) Night { WatchScreen(d, s.channel, { page = null }, { before = s; page = Page.Settings(d.id, s.channel) }) } else LaunchedEffect(Unit) { page = null }
                }
                is Page.Settings -> {
                    BackHandler { back() }
                    if (d != null) SettingsScreen(d, s.channel) { back() } else LaunchedEffect(Unit) { page = null; before = null }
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
                        AnimatedContent(tab, Modifier.weight(1f), { (fadeIn(tween(Motion.NORMAL, 60)) + scaleIn(tween(Motion.NORMAL, 60), .985f)) togetherWith fadeOut(tween(Motion.FAST)) }, label = "tab") { t ->
                            places.SaveableStateProvider("tab$t") {
                                when (t) {
                                    HOME -> HomeScreen({ tab = LIVE }, { d, c -> page = Page.Watch(d.id, c) }, { tab = RECORDINGS }, { tab = FAMILY }, { page = Page.Add }, { page = Page.Help })
                                    LIVE -> LiveScreen({ d, c -> page = Page.Watch(d.id, c) }, { page = Page.Add }, { page = Page.Help })
                                    RECORDINGS -> RecordingsScreen { page = Page.Add }
                                    FAMILY -> FamilyScreen { page = Page.Add }
                                    else -> ProfileScreen({ page = Page.Settings(it.id) }, { page = Page.Add }, { page = it })
                                }
                            }
                        }
                        NavigationBar(containerColor = Card, tonalElevation = 0.dp) {
                            listOf("Home" to Icons.Rounded.Home, "Live" to Icons.Rounded.Videocam, "Recordings" to Icons.Rounded.History, "Family" to Icons.Rounded.Group, "Settings" to Icons.Rounded.Settings).forEachIndexed { i, (name, icon) ->
                                NavigationBarItem(tab == i, { tab = i }, { Icon(icon, null) }, label = { Text(name, maxLines = 1, softWrap = false, autoSize = TextAutoSize.StepBased(minFontSize = 8.sp, maxFontSize = 13.sp)) },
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
