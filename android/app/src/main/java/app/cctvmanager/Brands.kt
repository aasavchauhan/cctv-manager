package app.cctvmanager

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.CheckCircle
import androidx.compose.material.icons.rounded.RemoveCircleOutline
import androidx.compose.material.icons.rounded.Tune
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp

private enum class Works { Yes, AfterSetup, No }

/** What people in India mostly have at home, and what each needs. Keep it the same as the table in README.md. */
private val BRANDS = listOf(
    Triple("CP PLUS", Works.Yes, "Live video, settings, old recordings and family logins."),
    Triple("Dahua", Works.Yes, "Uses the same system as CP PLUS."),
    Triple("Trueview", Works.Yes, "Live video and settings, on models with ONVIF."),
    Triple("Hikvision", Works.AfterSetup, "On the camera's web page, open Configuration, Network, Advanced Settings, Integration Protocol. Switch on ONVIF and add a user there. Sign in here with that user."),
    Triple("TP-Link Tapo", Works.AfterSetup, "In the Tapo app, make a camera account. Sign in here with it. Battery cameras do not work."),
    Triple("Imou and EZVIZ", Works.AfterSetup, "Some models only. Switch on ONVIF or RTSP in their own app first."),
    Triple("Prama, Godrej, Honeywell, Uniview, Zebronics, Secureye and others", Works.AfterSetup, "If the box or the manual says ONVIF, live video should work."),
    Triple("Cameras that only work with their maker's app", Works.No, "Ring, Nest, most Xiaomi cameras and most battery cameras."),
)

@Composable
fun BrandsSheet(onDone: () -> Unit) = ModalBottomSheet(onDone, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = Card) {
    Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).navigationBarsPadding().padding(horizontal = 22.dp).padding(bottom = 18.dp), Arrangement.spacedBy(18.dp)) {
        Text("Which cameras work?", style = MaterialTheme.typography.titleLarge)
        Text("Almost every camera with ONVIF, a standard that most brands share. Old recordings and family logins need a CP PLUS or Dahua recorder for now.", color = Soft)
        BRANDS.forEach { (name, works, text) ->
            Row {
                when (works) {
                    Works.Yes -> Icon(Icons.Rounded.CheckCircle, "Works", Modifier.padding(top = 1.dp).size(22.dp), Good)
                    Works.AfterSetup -> Icon(Icons.Rounded.Tune, "Works after a change", Modifier.padding(top = 1.dp).size(22.dp), Accent)
                    Works.No -> Icon(Icons.Rounded.RemoveCircleOutline, "Does not work", Modifier.padding(top = 1.dp).size(22.dp), Soft)
                }
                Column(Modifier.padding(start = 14.dp)) {
                    Text(name, style = MaterialTheme.typography.titleMedium)
                    Text(text, color = Soft, style = MaterialTheme.typography.bodyMedium)
                }
            }
        }
        Text("Tried on real devices so far: CP PLUS. Did yours work? Please tell us on the project page.", color = Soft, style = MaterialTheme.typography.bodyMedium)
        Big("Done", Modifier.fillMaxWidth(), quiet = true, onClick = onDone)
    }
}
