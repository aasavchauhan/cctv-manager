package app.cctvmanager

import android.app.UiModeManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.HelpOutline
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowRight
import androidx.compose.material.icons.automirrored.rounded.Logout
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Code
import androidx.compose.material.icons.rounded.Dns
import androidx.compose.material.icons.rounded.Favorite
import androidx.compose.material.icons.rounded.Flag
import androidx.compose.material.icons.rounded.Info
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Videocam
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

const val SOURCE = "https://github.com/jason-bourne-gg/cctv-manager"

/** Colours for people. Dark letters are easy to read on all of them. */
val SHADES = listOf(Color(0xFFF5B83D), Color(0xFF7FB6A8), Color(0xFFE39A7B), Color(0xFF9DB2E0), Color(0xFFC59BC9), Color(0xFF8FBF74))

@Composable
fun Avatar(name: String, color: Color, size: Dp = 42.dp) = Box(Modifier.size(size).clip(CircleShape).background(color), Alignment.Center) {
    Text(name.trim().take(1).uppercase().ifEmpty { "?" }, color = Color(0xFF15171A), style = if (size > 50.dp) MaterialTheme.typography.titleLarge else MaterialTheme.typography.titleMedium)
}

/** Android draws its own start screen, so it has to know about the choice too. */
fun tellSystem(context: Context) {
    if (Build.VERSION.SDK_INT >= 31) context.getSystemService(UiModeManager::class.java)
        .setApplicationNightMode(when (Model.look) { 1 -> UiModeManager.MODE_NIGHT_NO; 2 -> UiModeManager.MODE_NIGHT_YES; else -> UiModeManager.MODE_NIGHT_AUTO })
}

private fun role(d: Device) = if (d.guest) "watch only" else "full access"

@Composable
fun ProfileScreen(onOpen: (Device) -> Unit, onAdd: () -> Unit, onPage: (Page) -> Unit) {
    val context = LocalContext.current
    var editing by remember { mutableStateOf(false) }
    var brands by remember { mutableStateOf(false) }
    val main = Model.devices.firstOrNull { it.recorder } ?: Model.devices.firstOrNull()
    Column(Modifier.fillMaxSize().statusBarsPadding().verticalScroll(rememberScrollState())) {
        Title("Settings")
        Column(Modifier.padding(horizontal = 16.dp).padding(bottom = 28.dp), Arrangement.spacedBy(24.dp)) {
            Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(Card).clickable(onClickLabel = "Edit profile") { editing = true }.padding(16.dp), verticalAlignment = Alignment.CenterVertically) {
                Avatar(Model.myName.ifEmpty { main?.user ?: "" }, SHADES[Model.myShade], 56.dp)
                Column(Modifier.weight(1f).padding(start = 16.dp)) {
                    Text(Model.myName.ifEmpty { "Add your name" }, style = MaterialTheme.typography.titleLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(when { main == null -> "Not signed in"; main.guest -> "Watching ${main.name}, shared with you"; else -> "Owner, signed in as ${main.user}" }, color = Soft, style = MaterialTheme.typography.bodyMedium)
                }
                Icon(Icons.AutoMirrored.Rounded.KeyboardArrowRight, null, tint = Soft)
            }
            Group("Cameras") {
                Model.devices.forEach { d ->
                    val (state, color) = when {
                        Model.refused[d.id] == "login" && d.guest -> "The invite does not work any more" to Bad
                        Model.refused[d.id] == "changed" -> "Looks like another device" to Bad
                        Model.refused[d.id] != null -> "Password not accepted" to Bad
                        Model.up[d.id] == true -> "Ready" to Good
                        Model.up[d.id] == false -> "Not answering" to Soft
                        else -> "Checking" to Soft
                    }
                    // The state gets a line of its own, so that long names and big letters fit.
                    Row(Modifier.fillMaxWidth().clickable { onOpen(d) }.padding(horizontal = 16.dp, vertical = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                        Icon(if (d.recorder) Icons.Rounded.Dns else Icons.Rounded.Videocam, null, Modifier.size(24.dp), if (Model.up[d.id] == true) Accent else Soft)
                        Column(Modifier.weight(1f).padding(horizontal = 16.dp)) {
                            Text(d.name, style = MaterialTheme.typography.bodyLarge)
                            Text(listOf(d.model, d.ip).filter { it.isNotEmpty() }.joinToString(" · "), color = Soft, style = MaterialTheme.typography.bodyMedium)
                            Text(state, color = color, style = MaterialTheme.typography.labelMedium)
                        }
                        Icon(Icons.AutoMirrored.Rounded.KeyboardArrowRight, null, tint = Soft)
                    }
                }
                RowLine("Add a camera or recorder", icon = Icons.Rounded.Add, tint = Accent, onClick = onAdd)
            }
            Group("Appearance") { Choices(listOf("Automatic", "Light", "Dark"), Model.look, Modifier.padding(12.dp)) { Model.look = it; Model.save(); tellSystem(context) } }
            LockRow()
            Group("Help") {
                RowLine("FAQs", "Passwords, family, watching from outside", Icons.AutoMirrored.Rounded.HelpOutline, onClick = { onPage(Page.Help) })
                RowLine("Which cameras work?", "CP PLUS, Dahua, Hikvision, Trueview, Tapo and more", Icons.Rounded.Videocam, onClick = { brands = true })
            }
            Group("About") {
                RowLine("Source code", "Free for everyone. Ideas and fixes are welcome.", Icons.Rounded.Code, onClick = { context.open(Intent(Intent.ACTION_VIEW, Uri.parse(SOURCE))) })
                RowLine("Credits", "The open-source work inside this app", Icons.Rounded.Favorite, onClick = { onPage(Page.Credits) })
                if (Model.log.exists()) RowLine("Share problem report", "Holds no passwords, but it can show the names and addresses of your cameras. Read it before you post it.", Icons.Rounded.Flag, onClick = {
                    context.open(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, Model.log.readText().takeLast(20_000)), "Share problem report"))
                })
                RowLine("Look for a new version", "Opens the download page. The app does not check by itself.", Icons.Rounded.Refresh, onClick = { context.open(Intent(Intent.ACTION_VIEW, Uri.parse("$SOURCE/releases/latest"))) })
                RowLine("Version ${remember { context.packageManager.getPackageInfo(context.packageName, 0).versionName }}", icon = Icons.Rounded.Info)
            }
            Text(buildAnnotatedString { append("Made with "); withStyle(SpanStyle(color = Color(0xFFE5484D))) { append("\u2665\uFE0E") }; append(" in India") }, Modifier.fillMaxWidth(), color = Soft, style = MaterialTheme.typography.bodyMedium, textAlign = TextAlign.Center)
        }
    }
    if (editing) ProfileSheet { editing = false }
    if (brands) BrandsSheet { brands = false }
}

@Composable
private fun ProfileSheet(onDone: () -> Unit) {
    var out by remember { mutableStateOf(false) }
    ModalBottomSheet({ Model.save(); onDone() }, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = Card) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).imePadding().navigationBarsPadding().padding(horizontal = 22.dp).padding(bottom = 18.dp), Arrangement.spacedBy(16.dp)) {
            Text("Your profile", style = MaterialTheme.typography.titleLarge)
            OutlinedTextField(Model.myName, { Model.myName = it.take(30) }, Modifier.fillMaxWidth(), label = { Text("Your name") }, singleLine = true)
            FlowRow(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
                SHADES.forEachIndexed { i, c ->
                    Box(Modifier.size(48.dp).clip(CircleShape).clickable { Model.myShade = i }.semantics { role = Role.RadioButton; selected = i == Model.myShade; contentDescription = "Colour ${i + 1}" }
                        .then(if (i == Model.myShade) Modifier.border(2.dp, Ink, CircleShape) else Modifier).padding(6.dp).clip(CircleShape).background(c))
                }
            }
            Text("Your name and colour stay on this phone.", color = Soft, style = MaterialTheme.typography.bodyMedium)
            if (Model.devices.isNotEmpty()) {
                Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(Raised).padding(14.dp), Arrangement.spacedBy(8.dp)) {
                    Text("Signed in on this phone", color = Soft, style = MaterialTheme.typography.labelMedium)
                    Model.devices.forEach { d -> Text("${d.name}: ${d.user}, ${role(d)}") }
                }
                Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).clickable { out = true }.padding(vertical = 14.dp), verticalAlignment = Alignment.CenterVertically) {
                    Icon(Icons.AutoMirrored.Rounded.Logout, null, tint = Bad)
                    Text("Sign out on this phone", Modifier.padding(start = 14.dp), color = Bad, style = MaterialTheme.typography.labelLarge)
                }
            }
            Big("Done", Modifier.fillMaxWidth()) { Model.save(); onDone() }
        }
    }
    if (out) Ask("Sign out?", "This removes your cameras and their passwords from this phone. Nothing changes on the cameras or the recorder.", "Sign out", true, { out = false }) {
        out = false
        onDone()
        Model.signOut()
    }
}
