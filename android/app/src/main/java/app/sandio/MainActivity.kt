package app.sandio

import android.app.Activity
import android.os.Bundle
import android.util.Log
import java.io.DataInputStream
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.concurrent.thread

class MainActivity : Activity() {
    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        thread {
            val start = System.currentTimeMillis()
            val exe = File(applicationInfo.nativeLibraryDir, "libsandio-peer.so")
            val home = File(filesDir, "probe").apply { mkdirs() }
            val p = ProcessBuilder(exe.path).apply {
                environment()["TMPDIR"] = cacheDir.path
                environment()["LD_LIBRARY_PATH"] = applicationInfo.nativeLibraryDir
                environment()["HOME"] = filesDir.path
            }.start()
            thread { p.errorStream.bufferedReader().forEachLine { Log.e("Probe", it) } }
            val room = "0102030405060708"
            fun send(s: String) {
                val body = s.toByteArray()
                val b = ByteBuffer.allocate(5 + body.size).order(ByteOrder.LITTLE_ENDIAN)
                b.putInt(body.size + 1).put(0).put(body)
                p.outputStream.write(b.array()); p.outputStream.flush()
            }
            send("""{"c":"init","n":1,"v":1,"home":"${home.path}","seed":"${"07".repeat(32)}","name":"Phone","port":0,"lan":true,"relays":[],"rooms":[],"active":null}""")
            thread {
                Thread.sleep(6000)
                runCatching { send("""{"c":"quit","n":9}""") }
            }
            val input = DataInputStream(p.inputStream)
            try {
                while (true) {
                    val n = Integer.reverseBytes(input.readInt())
                    val b = ByteArray(n); input.readFully(b)
                    Log.i("Probe", "${System.currentTimeMillis() - start} ms " + String(b, 1, n - 1))
                }
            } catch (e: Exception) { Log.i("Probe", "end $e exit ${p.waitFor()}") }
        }
    }
}
