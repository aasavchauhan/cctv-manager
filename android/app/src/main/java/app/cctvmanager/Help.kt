package app.cctvmanager

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.KeyboardArrowDown
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Questions people really ask. Keep the short version in docs/index.html in step. */
private val QUESTIONS = listOf(
    "Getting started" to listOf(
        "The app does not find my cameras" to "Check that your phone is on the same Wi-Fi as the cameras, and that the recorder is switched on. A guest Wi-Fi often keeps devices apart, so use the main one.\n\nStill nothing? Choose \"Type the address\". You can find the address in the recorder's own menu under Network, or in your router's list of devices. It looks like 192.168.0.100.",
        "Which password do I need?" to "The password of the recorder, not the one of your Wi-Fi. It is the same one you type on the screen that is connected to the recorder. The person who installed the cameras usually chose it.",
        "I do not know the password" to "Ask the person who installed the cameras. Most recorders also have \"Forgot password\" on their own screen. The app cannot read or reset it.",
        "It says the password is wrong, but it is right" to "Check capital letters and the user name, which is usually admin. After a few wrong tries most devices lock themselves for about half an hour, even for the right password. Wait, then try once more.\n\nHikvision needs a separate user that you add under ONVIF.",
    ),
    "Watching" to listOf(
        "Can I watch when I am not at home?" to "Yes, with a VPN to your home. Many routers have one built in, often called WireGuard or OpenVPN. Switch it on when you are away, and the app works as if you were at home.\n\nPlease do not open your cameras to the internet without a VPN. That is how cameras get broken into.",
        "The video stops or is slow" to "Go closer to the Wi-Fi router and try again. In full view, tap HD to switch to the smaller picture. Wi-Fi extenders often make video slower.",
        "One camera stays black" to "The recorder gets no picture from that camera. Check its power and its cable. If the camera works on the recorder's own screen, use \"Share problem report\" in Settings.",
        "Where are my photos and videos?" to "In your phone's gallery, in the album \"CCTV Manager\".",
        "Why are there no old recordings?" to "Only recorders keep old video, and the app can read it from CP PLUS and Dahua recorders for now. If a day is empty, the recorder did not record, or its disk was full and it wrote over that day.",
        "Can the app tell me when something moves?" to "Not yet. It is on our list.",
    ),
    "Family" to listOf(
        "How do I share the cameras?" to "Open Family and tap \"Invite someone\". Send the link, and tell the person the 6-digit code yourself. They get their own login that can only watch.",
        "What can I see about them?" to "When each person last watched, and their visits of the last 30 days. The recorder keeps this list. The invite tells them about it.",
        "Someone should not watch any more" to "Open Family, tap the name and choose \"Remove\". It works at once.",
        "A phone was lost or stolen" to "If it belonged to a family member, remove that person under Family. If it was yours, change the password on the recorder.",
    ),
    "The app" to listOf(
        "Does the app send my video or password anywhere?" to "No. It talks only to your own cameras. There is no account with us and no cloud, so there is nothing we could see.",
        "What does it cost?" to "Nothing. There are no ads and no subscription. The app is made by volunteers.",
        "I have a new phone" to "Install the app there and sign in again with the recorder password. On the old phone, open Settings, tap your profile and choose \"Sign out on this phone\".",
    ),
)

@Composable
private fun Page(title: String, onBack: () -> Unit, content: @Composable () -> Unit) {
    BackHandler(onBack = onBack)
    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding()) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton(onBack) { Icon(Icons.AutoMirrored.Rounded.ArrowBack, "Back") }
            Text(title, Modifier.padding(start = 4.dp), style = MaterialTheme.typography.titleLarge)
        }
        content()
    }
}

@Composable
fun HelpScreen(onBack: () -> Unit) = Page("Help", onBack) {
    var brands by remember { mutableStateOf(false) }
    Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).padding(top = 8.dp, bottom = 28.dp), Arrangement.spacedBy(24.dp)) {
        Big("Which cameras work?", Modifier.fillMaxWidth(), quiet = true) { brands = true }
        QUESTIONS.forEach { (title, list) -> Group(title) { list.forEach { (q, a) -> Question(q, a) } } }
    }
    if (brands) BrandsSheet { brands = false }
}

@Composable
private fun Question(question: String, answer: String) {
    var open by rememberSaveable(question) { mutableStateOf(false) }
    val turn by animateFloatAsState(if (open) 180f else 0f, label = "arrow")
    Column(Modifier.fillMaxWidth().clickable(onClickLabel = if (open) "Close" else "Open") { open = !open }.semantics { stateDescription = if (open) "Open" else "Closed" }) {
        Row(Modifier.heightIn(min = 56.dp).padding(horizontal = 16.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(question, Modifier.weight(1f).padding(end = 12.dp), style = MaterialTheme.typography.bodyLarge)
            Icon(Icons.Rounded.KeyboardArrowDown, null, Modifier.graphicsLayer { rotationZ = turn }, Soft)
        }
        AnimatedVisibility(open) { Text(answer, Modifier.padding(start = 16.dp, end = 16.dp, bottom = 16.dp), color = Soft, style = MaterialTheme.typography.bodyMedium) }
    }
}

/** Everyone whose work is inside this app. The file is made by tools/credits.py. */
@Composable
fun CreditsScreen(onBack: () -> Unit) = Page("Credits", onBack) {
    val app = LocalContext.current.applicationContext
    val text by produceState(emptyList<String>()) {
        value = withContext(Dispatchers.IO) { runCatching { app.assets.open("credits.txt").bufferedReader().readText().split(Regex("\n\\s*\n")) }.getOrElse { listOf("See CREDITS.txt in the source code.") } }
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 20.dp, end = 20.dp, top = 8.dp, bottom = 40.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        items(text) { p ->
            if (p.startsWith("# ")) Text(p.drop(2), Modifier.padding(top = 14.dp), style = MaterialTheme.typography.titleMedium)
            else Text(p, color = Soft, style = MaterialTheme.typography.bodyMedium)
        }
    }
}
