// Android side of the doc-surgery plugin. It only reads metadata the Rust
// side cannot get on its own; all document work happens in Rust.

package app.surgeryforfiles.docsurgery

import android.app.Activity
import android.content.ClipData
import android.content.Intent
import android.view.DragAndDropPermissions
import android.view.DragEvent
import android.webkit.WebView
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.OpenableColumns
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

@InvokeArg
class DisplayNameArgs {
    lateinit var uri: String
}

@InvokeArg
class StartHelperArgs {
    var port: Int = 47123
    lateinit var token: String
}

private const val TERMUX = "com.termux"
private const val RUN_COMMAND = "com.termux.permission.RUN_COMMAND"

@InvokeArg
class UriArgs {
    lateinit var uri: String
}

private val ACCEPTED_TYPES = setOf(
    "application/pdf",
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    "image/jpeg",
    "image/png",
    "application/octet-stream"
)

@TauriPlugin
class DocSurgeryPlugin(private val activity: Activity) : Plugin(activity) {
    /// Files handed to the app (Share / Open with / drag-and-drop) that the
    /// UI has not picked up yet.
    private val pending = mutableListOf<String>()
    /// Keeps read access to dropped files alive until the next drop.
    private var dropPermissions: DragAndDropPermissions? = null

    override fun load(webView: WebView) {
        super.load(webView)
        collect(activity.intent)
        // Files dragged in from another app in split screen.
        webView.setOnDragListener { _, event ->
            when (event.action) {
                DragEvent.ACTION_DRAG_STARTED -> {
                    val d = event.clipDescription
                    d != null && (0 until d.mimeTypeCount).any { d.getMimeType(it) in ACCEPTED_TYPES || d.getMimeType(it).startsWith("application/") }
                }
                DragEvent.ACTION_DROP -> {
                    dropPermissions?.release()
                    dropPermissions = activity.requestDragAndDropPermissions(event)
                    val uris = urisOf(event.clipData)
                    if (uris.isNotEmpty()) announce(uris)
                    true
                }
                else -> true
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        collect(intent)
    }

    private fun collect(intent: Intent?) {
        if (intent == null) return
        val uris = mutableListOf<String>()
        when (intent.action) {
            Intent.ACTION_VIEW -> intent.data?.let { uris.add(it.toString()) }
            Intent.ACTION_SEND -> {
                @Suppress("DEPRECATION")
                (intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM))?.let { uris.add(it.toString()) }
            }
            Intent.ACTION_SEND_MULTIPLE -> {
                @Suppress("DEPRECATION")
                intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM)?.forEach { uris.add(it.toString()) }
            }
        }
        uris.addAll(urisOf(intent.clipData).filter { it !in uris })
        if (uris.isNotEmpty()) announce(uris)
        // Handle each intent once, also after the activity is recreated.
        intent.action = null
    }

    private fun urisOf(clip: ClipData?): List<String> {
        if (clip == null) return emptyList()
        return (0 until clip.itemCount).mapNotNull { clip.getItemAt(it).uri?.toString() }
    }

    private fun announce(uris: List<String>) {
        synchronized(pending) { pending.addAll(uris.filter { it !in pending }) }
        val ev = JSObject()
        ev.put("count", uris.size)
        trigger("incoming", ev)
    }

    /// Hands the waiting files to the UI (and forgets them).
    @Command
    fun takeIncoming(invoke: Invoke) {
        val list = synchronized(pending) { val copy = pending.toList(); pending.clear(); copy }
        val res = JSObject()
        res.put("uris", org.json.JSONArray(list))
        invoke.resolve(res)
    }

    /// Asks Android to keep read access to a picked file, so it can be
    /// reopened later from Recent files. Not every source allows it.
    @Command
    fun persistAccess(invoke: Invoke) {
        val args = invoke.parseArgs(UriArgs::class.java)
        val res = JSObject()
        val ok = try {
            activity.contentResolver.takePersistableUriPermission(Uri.parse(args.uri), Intent.FLAG_GRANT_READ_URI_PERMISSION)
            true
        } catch (e: Exception) { false }
        res.put("kept", ok)
        invoke.resolve(res)
    }

    /// The file name the user sees (e.g. "Report.pdf") for a document picked
    /// with the system file picker. Empty when the provider does not say.
    @Command
    fun displayName(invoke: Invoke) {
        val args = invoke.parseArgs(DisplayNameArgs::class.java)
        val res = JSObject()
        try {
            activity.contentResolver.query(
                Uri.parse(args.uri),
                arrayOf(OpenableColumns.DISPLAY_NAME),
                null,
                null,
                null
            )?.use { cursor ->
                if (cursor.moveToFirst()) {
                    val i = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                    if (i >= 0 && !cursor.isNull(i)) {
                        res.put("name", cursor.getString(i))
                    }
                }
            }
        } catch (e: Exception) {
            // Some providers refuse metadata queries; the Rust side falls back.
        }
        invoke.resolve(res)
    }

    /// Is Termux installed, and may we ask it to run commands?
    @Command
    fun helperAvailability(invoke: Invoke) {
        val res = JSObject()
        val installed = try {
            activity.packageManager.getPackageInfo(TERMUX, 0); true
        } catch (e: PackageManager.NameNotFoundException) { false }
        res.put("termuxInstalled", installed)
        res.put("permission", activity.checkSelfPermission(RUN_COMMAND) == PackageManager.PERMISSION_GRANTED)
        invoke.resolve(res)
    }

    /// Starts `surgery-helper` in Termux, in the background. Asks for the
    /// permission first if needed (the user then taps Start again).
    @Command
    fun startHelper(invoke: Invoke) {
        val args = invoke.parseArgs(StartHelperArgs::class.java)
        val res = JSObject()
        if (activity.checkSelfPermission(RUN_COMMAND) != PackageManager.PERMISSION_GRANTED) {
            activity.requestPermissions(arrayOf(RUN_COMMAND), 4711)
            res.put("started", false)
            res.put("askedPermission", true)
            invoke.resolve(res)
            return
        }
        val intent = Intent().apply {
            setClassName(TERMUX, "com.termux.app.RunCommandService")
            action = "com.termux.RUN_COMMAND"
            putExtra("com.termux.RUN_COMMAND_PATH", "/data/data/com.termux/files/usr/bin/surgery-helper")
            putExtra("com.termux.RUN_COMMAND_ARGUMENTS", arrayOf("--token", args.token, "--port", args.port.toString()))
            putExtra("com.termux.RUN_COMMAND_BACKGROUND", true)
        }
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                activity.startForegroundService(intent)
            } else {
                activity.startService(intent)
            }
            res.put("started", true)
            res.put("askedPermission", false)
            invoke.resolve(res)
        } catch (e: Exception) {
            invoke.reject("Termux could not start the helper: ${e.message}")
        }
    }
}
