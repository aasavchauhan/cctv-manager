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
import org.json.JSONArray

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
fun HelpScreen(onBack: () -> Unit) = Page("FAQs", onBack) {
    var brands by remember { mutableStateOf(false) }
    // The questions are in core/faq.txt, so both apps give the same answers.
    val questions by produceState(emptyList<Pair<String, List<Pair<String, String>>>>()) {
        value = try {
            (Core.ask("help") as JSONArray).objects().map { s -> s.getString("title") to s.getJSONArray("list").objects().map { it.getString("q") to it.getString("a") } }
        } catch (e: Exception) { plain(e); emptyList() }
    }
    Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).padding(top = 8.dp, bottom = 28.dp), Arrangement.spacedBy(24.dp)) {
        Big("Which cameras work?", Modifier.fillMaxWidth(), quiet = true) { brands = true }
        questions.forEach { (title, list) -> Group(title, grows = false) { list.forEach { (q, a) -> Question(q, a) } } }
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
