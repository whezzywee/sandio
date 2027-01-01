package app.sandio

import android.app.PictureInPictureParams
import android.content.res.Configuration
import android.os.Bundle
import android.util.Rational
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
    /** Leaving the app while watching keeps the picture in a small window. */
    override fun onUserLeaveHint() {
        super.onUserLeaveHint()
        val size = Screen.size
        if (Screen.watching == null || !Screen.started || size == null) return
        val shape = (size.first.toFloat() / size.second).coerceIn(0.42f, 2.38f)
        runCatching { enterPictureInPictureMode(PictureInPictureParams.Builder().setAspectRatio(Rational((shape * 1000).toInt(), 1000)).build()) }
    }
    override fun onPictureInPictureModeChanged(on: Boolean, config: Configuration) {
        super.onPictureInPictureModeChanged(on, config)
        Screen.small = on
    }
    override fun onStop() { super.onStop(); Sandio.show(false) }
}
