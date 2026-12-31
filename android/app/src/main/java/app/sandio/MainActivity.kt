package app.sandio

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import org.json.JSONArray
import org.json.JSONObject

class MainActivity : ComponentActivity() {
    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val bars = SystemBarStyle.dark(0)
        enableEdgeToEdge(bars, bars)
        if (BuildConfig.DEBUG) intent.getStringExtra("bootstrap")?.let {
            Sandio.testNetwork = JSONObject().put("bootstrap", JSONArray(it))
        }
        setContent { Look { Main() } }
    }
    override fun onStart() { super.onStart(); Sandio.show(true) }
    override fun onStop() { super.onStop(); Sandio.show(false) }
}
