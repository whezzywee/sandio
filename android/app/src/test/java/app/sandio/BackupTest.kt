package app.sandio

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class BackupTest {
    private fun account() = JSONObject(
        """{"name":"Mo","seed":"${"01".repeat(32)}","old":"${"02".repeat(32)}","active":"${"0a".repeat(8)}",
        "rooms":[{"id":"${"0a".repeat(8)}","name":"Den","secret":"${"0b".repeat(10)}","key":"${"0c".repeat(32)}","enc":"${"0d".repeat(32)}",
        "invite":null,"joining":false,"extra":1}],"devices":[{"key":"${"0e".repeat(32)}","name":"PC"}],"blocked":["${"0f".repeat(32)}"],
        "pcs":[],"settings":{"scale":125}}"""
    )

    @Test fun keepsWhatThisPhoneKnows() {
        val o = restoredState(account())
        assertEquals(setOf("seed", "old", "name", "rooms", "active", "devices", "blocked"), o.keys().asSequence().toSet())
        val room = o.getJSONArray("rooms").getJSONObject(0)
        assertEquals("Den", room.getString("name"))
        assertTrue(room.isNull("invite") && !room.has("extra"))
        assertEquals("PC", o.getJSONArray("devices").getJSONObject(0).getString("name"))
        assertEquals(1, o.getJSONArray("blocked").length())
    }

    @Test fun refusesDamagedAccounts() {
        for (change in listOf<(JSONObject) -> Unit>(
            { it.put("seed", "01") }, { it.remove("old") }, { it.put("blocked", JSONArray().put("x")) },
            { it.getJSONArray("rooms").getJSONObject(0).put("secret", "zz") }, { it.getJSONArray("rooms").getJSONObject(0).put("key", "../") },
            { it.getJSONArray("rooms").getJSONObject(0).put("id", "../../x") }, { it.getJSONArray("devices").getJSONObject(0).put("key", "") }
        )) assertTrue(runCatching { restoredState(account().also(change)) }.isFailure)
    }
}
