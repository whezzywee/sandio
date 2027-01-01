package app.sandio

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.time.LocalDate
import kotlinx.coroutines.delay
import org.json.JSONArray
import org.json.JSONObject

// Your account in one encrypted file, and back from it. The engine does both, see peer/lib/backup.js.

/** What goes into a backup. A PC reads the same names. */
fun accountState(store: Store, active: String?): JSONObject = JSONObject().put("name", store.name).put("seed", store.seed)
    .put("old", store.old.hex()).put("rooms", store.rooms).put("active", active ?: JSONObject.NULL)
    .put("devices", store.devices ?: JSONArray()).put("blocked", store.blocked)

/** What this phone saves for an account from a backup. Throws when something in it is not as it should be. */
fun restoredState(o: JSONObject): JSONObject {
    fun hex(from: JSONObject, name: String, bytes: Int) = from.getString(name).also { requireNotNull(it.unhex(bytes)) }
    fun maybe(from: JSONObject, name: String, bytes: Int) = if (from.isNull(name)) null else hex(from, name, bytes)
    val rooms = JSONArray()
    val from = o.getJSONArray("rooms")
    require(from.length() <= 64)
    for (i in 0 until from.length()) from.getJSONObject(i).let { r ->
        rooms.put(JSONObject().put("id", hex(r, "id", 8)).put("name", cleanName(r.getString("name"), "Home"))
            .put("secret", hex(r, "secret", 10)).put("key", maybe(r, "key", 32)).put("enc", maybe(r, "enc", 32))
            .put("invite", maybe(r, "invite", 10)).put("joining", r.optBoolean("joining")))
    }
    val devices = JSONArray()
    val linked = o.optJSONArray("devices") ?: JSONArray()
    require(linked.length() <= 4)
    for (i in 0 until linked.length()) linked.getJSONObject(i).let { d ->
        devices.put(JSONObject().put("key", hex(d, "key", 32)).put("name", cleanName(d.getString("name"), "Device")))
    }
    val blocked = JSONArray()
    val keys = o.optJSONArray("blocked") ?: JSONArray()
    for (i in 0 until keys.length()) blocked.put(keys.getString(i).also { requireNotNull(it.unhex(32)) })
    return JSONObject().put("seed", hex(o, "seed", 32)).put("old", hex(o, "old", 32)).put("name", cleanName(o.getString("name"), "Player"))
        .put("rooms", rooms).put("active", maybe(o, "active", 8) ?: "").put("devices", devices).put("blocked", blocked)
}

private const val SHORTEST = 10

@Composable
private fun Fact(icon: String, text: String) = Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
    Sym(icon, 19.dp, Sand)
    Label(text, 14.sp, Ink, Modifier.weight(1f))
}

@Composable
private fun Password(value: String, hint: String, change: (String) -> Unit) = Entry(
    value, { change(it.take(256)) }, hint, Modifier.fillMaxWidth(),
    keys = KeyboardOptions(keyboardType = KeyboardType.Password, autoCorrectEnabled = false), visual = PasswordVisualTransformation()
)

@Composable
fun MakeBackup(close: () -> Unit) {
    var password by remember { mutableStateOf("") }
    var again by remember { mutableStateOf("") }
    val save = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { to ->
        if (to != null && password.isNotEmpty()) Sandio.backup(to, password) { close() }
    }
    // Android goes on hiding the whole screen from screenshots and sharing when another app's page opens on top of a hidden one.
    var leaving by remember { mutableIntStateOf(0) }
    LaunchedEffect(leaving) {
        if (leaving == 0) return@LaunchedEffect
        delay(120)
        save.launch("Sandio ${LocalDate.now()}.sandio")
    }
    Menu({ if (!Sandio.packing) close() }, secure = leaving == 0) {
        Title("Back up your account", 22.sp)
        Column(Modifier.fillMaxWidth().background(Side, RoundedCornerShape(20.dp)).padding(16.dp), Arrangement.spacedBy(12.dp)) {
            Fact("check", "Your account, rooms, chats, linked devices, profile and room emojis.")
            Fact("folder", "Not inside: files in vaults, and files and full-size pictures you sent or received.")
            Fact("lock", "Whoever has the file and the password can be you. Nobody can reset the password.")
        }
        Password(password, "Password") { password = it }
        Password(again, "The same password again") { again = it }
        if (password.isNotEmpty() && password.codePointCount(0, password.length) < SHORTEST)
            Label("Use at least 10 characters. A few random words work well.", 14.sp)
        else if (again.isNotEmpty() && again != password) Label("The two passwords are different.", 14.sp)
        if (Sandio.packing) Busy("Making your backup…")
        else Push("Save backup", Modifier.fillMaxWidth(), "lock", Accent, password.codePointCount(0, password.length) >= SHORTEST && again == password) { leaving++ }
    }
}

@Composable
private fun Busy(text: String) = Row(Modifier.fillMaxWidth().padding(8.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
    Spin(20.dp)
    Label(text, 15.sp, Sand)
}

@Composable
fun RestoreBackup() {
    var file by remember { mutableStateOf<Uri?>(null) }
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { file = it }
    Push("Restore a backup", Modifier.fillMaxWidth(), "lock") { pick.launch(arrayOf("*/*")) }
    val from = file ?: return
    var password by remember { mutableStateOf("") }
    var problem by remember { mutableStateOf<String?>(null) }
    Menu({ if (!Sandio.packing) file = null }, secure = true) {
        Title("Restore your account", 22.sp)
        Column(Modifier.fillMaxWidth().background(Side, RoundedCornerShape(20.dp)).padding(16.dp), Arrangement.spacedBy(12.dp)) {
            Fact("users", "Your rooms, chats, linked devices and profile come back. You can write in a room again as soon as someone from it is online.")
            Fact("mobile", "Your account moves here. An old copy on another phone or PC stops working.")
            Fact("download", "Everyone in your rooms needs Sandio 0.15 or newer first.")
        }
        Password(password, "Password") { password = it; problem = null }
        problem?.let { Label(it, 14.sp, Rose) }
        if (Sandio.packing) Busy("Opening your backup…")
        else Push("Restore", Modifier.fillMaxWidth(), "check", Accent, password.isNotEmpty()) { Sandio.restore(from, password) { problem = it } }
    }
}

/** Why nothing can be written in a room that came from a backup. */
fun restoredText(room: Room): String? = when {
    room.writes == null -> null
    room.writes == "waiting" && room.members.size < 2 -> "You restored this room. If nobody joined it after the backup, you can go on here."
    room.writes == "waiting" -> "You restored this room. You can write here as soon as one of your friends in it is online."
    else -> "You restored your account somewhere else, so this copy no longer reaches this room."
}
