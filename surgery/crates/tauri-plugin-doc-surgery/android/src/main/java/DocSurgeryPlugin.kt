// Android side of the doc-surgery plugin. It only reads metadata the Rust
// side cannot get on its own; all document work happens in Rust.

package app.surgeryforfiles.docsurgery

import android.app.Activity
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.IntentFilter
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.provider.DocumentsContract
import android.webkit.MimeTypeMap
import androidx.activity.result.ActivityResult
import androidx.core.content.FileProvider
import app.tauri.annotation.ActivityCallback
import java.io.File
import java.io.FileInputStream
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

@InvokeArg
class ShareArgs {
    lateinit var paths: Array<String>
    lateinit var mimes: Array<String>
    var title: String = "Send to"
    /// "claude" or "gemini": open that app straight away (the share sheet
    /// when it is not installed).
    var target: String? = null
    /// What to ask, put in the message and on the clipboard.
    var text: String? = null
}

/// Android package of each app the files can go straight to.
private val TARGET_APPS = mapOf(
    "claude" to "com.anthropic.claude",
    "gemini" to "com.google.android.apps.bard",
)

@InvokeArg
class SaveFolderArgs {
    lateinit var paths: Array<String>
    lateinit var names: Array<String>
    lateinit var mimes: Array<String>
    /// A new folder with this name is made inside the picked folder.
    lateinit var folder: String
    /// Ask for a folder even when one was picked before.
    var choose: Boolean = false
}

@InvokeArg
class CopyArgs {
    lateinit var text: String
    var label: String = "Text"
}

private const val PREFS = "doc-surgery"
private const val CLAUDE_FOLDER = "claudeFolder"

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
            // Python is started directly: Termux runs a script's "#!/usr/bin/env python3"
            // line as plain "env" (dropping "python3"), which then fails.
            putExtra("com.termux.RUN_COMMAND_PATH", "/data/data/com.termux/files/usr/bin/python3")
            putExtra(
                "com.termux.RUN_COMMAND_ARGUMENTS",
                arrayOf("/data/data/com.termux/files/usr/bin/surgery-helper", "--token", args.token, "--port", args.port.toString())
            )
            putExtra("com.termux.RUN_COMMAND_BACKGROUND", true)
            // Termux reports back here if the helper stops (or cannot run),
            // with its error and output, so the app can say why.
            putExtra("com.termux.RUN_COMMAND_PENDING_INTENT", resultIntent())
        }
        helperResult = null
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

    /// What Termux last reported about the helper command: set only when
    /// the command stopped or could not run.
    @Volatile private var helperResult: String? = null
    private var resultReceiver: BroadcastReceiver? = null

    private fun resultIntent(): PendingIntent {
        val action = activity.packageName + ".HELPER_RESULT"
        if (resultReceiver == null) {
            val r = object : BroadcastReceiver() {
                override fun onReceive(c: Context, i: Intent) {
                    val b = i.getBundleExtra("result") ?: return
                    val parts = mutableListOf<String>()
                    val err = b.getInt("err", -1)
                    val errmsg = b.getString("errmsg")?.trim().orEmpty()
                    if (err != -1 && errmsg.isNotEmpty()) parts.add(errmsg)
                    val stderr = b.getString("stderr")?.trim().orEmpty()
                    if (stderr.isNotEmpty()) parts.add(stderr.takeLast(800))
                    val stdout = b.getString("stdout")?.trim().orEmpty()
                    if (parts.isEmpty() && stdout.isNotEmpty()) parts.add(stdout.takeLast(400))
                    if (b.containsKey("exitCode")) parts.add("(exit code ${b.getInt("exitCode")})")
                    helperResult = parts.joinToString("\n").ifEmpty { "The helper stopped without saying why." }
                }
            }
            val f = IntentFilter(action)
            if (Build.VERSION.SDK_INT >= 33) {
                activity.registerReceiver(r, f, Context.RECEIVER_NOT_EXPORTED)
            } else {
                activity.registerReceiver(r, f)
            }
            resultReceiver = r
        }
        val back = Intent(action).setPackage(activity.packageName)
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or (if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0)
        return PendingIntent.getBroadcast(activity, 4712, back, flags)
    }

    /// Termux's report on the helper command, if it stopped.
    @Command
    fun helperResult(invoke: Invoke) {
        val res = JSObject()
        res.put("result", helperResult)
        invoke.resolve(res)
    }

    /// Opens Termux, to paste the helper's install line.
    @Command
    fun openTermux(invoke: Invoke) {
        val intent = activity.packageManager.getLaunchIntentForPackage(TERMUX)
        if (intent == null) {
            invoke.reject("Termux is not installed.")
            return
        }
        try {
            activity.startActivity(intent)
            invoke.resolve(JSObject())
        } catch (e: Exception) {
            invoke.reject("Could not open Termux: ${e.message}")
        }
    }

    // ---- Sending files to other apps (Claude and others) ----

    /// Opens the Android share sheet with these files from the app's cache.
    @Command
    fun shareFiles(invoke: Invoke) {
        val args = invoke.parseArgs(ShareArgs::class.java)
        try {
            val authority = activity.packageName + ".fileprovider"
            val uris = ArrayList<Uri>()
            for (p in args.paths) uris.add(FileProvider.getUriForFile(activity, authority, File(p)))
            if (uris.isEmpty()) { invoke.reject("Nothing to share."); return }
            val kinds = args.mimes.toSet()
            val type = when {
                kinds.size == 1 -> kinds.first()
                kinds.all { it.startsWith("image/") } -> "image/*"
                else -> "*/*"
            }
            val intent = if (uris.size == 1) {
                Intent(Intent.ACTION_SEND).apply { putExtra(Intent.EXTRA_STREAM, uris[0]) }
            } else {
                Intent(Intent.ACTION_SEND_MULTIPLE).apply { putParcelableArrayListExtra(Intent.EXTRA_STREAM, uris) }
            }
            intent.type = type
            val clip = ClipData.newUri(activity.contentResolver, "files", uris[0])
            for (u in uris.drop(1)) clip.addItem(ClipData.Item(u))
            intent.clipData = clip
            intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            val ask = args.text?.trim().orEmpty()
            if (ask.isNotEmpty()) {
                intent.putExtra(Intent.EXTRA_TEXT, ask)
                // Not every app fills its message box from a share: the ask is
                // on the clipboard too, ready to paste.
                activity.getSystemService(ClipboardManager::class.java)
                    .setPrimaryClip(ClipData.newPlainText("Ask", ask))
            }
            val res = JSObject()
            val pkg = TARGET_APPS[args.target]
            if (pkg != null) {
                try {
                    activity.startActivity(Intent(intent).setPackage(pkg))
                    res.put("direct", true)
                    invoke.resolve(res)
                    return
                } catch (e: android.content.ActivityNotFoundException) {
                    // Not installed (or it takes no files): use the share sheet.
                }
            }
            val chooser = Intent.createChooser(intent, args.title)
            chooser.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            activity.startActivity(chooser)
            res.put("direct", false)
            invoke.resolve(res)
        } catch (e: Exception) {
            invoke.reject("Could not open the share sheet: ${e.message}")
        }
    }

    private var pendingSave: SaveFolderArgs? = null

    /// Saves files into a new folder inside a folder the user picks once
    /// (remembered for next time), so they can be attached from any chat.
    @Command
    fun saveToFolder(invoke: Invoke) {
        val args = invoke.parseArgs(SaveFolderArgs::class.java)
        val saved = activity.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString(CLAUDE_FOLDER, null)
        if (!args.choose && saved != null && canWrite(saved)) {
            writeAll(invoke, Uri.parse(saved), args)
            return
        }
        pendingSave = args
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
        }
        startActivityForResult(invoke, intent, "folderPicked")
    }

    @ActivityCallback
    fun folderPicked(invoke: Invoke, result: ActivityResult) {
        val uri = result.data?.data
        val args = pendingSave
        pendingSave = null
        if (result.resultCode != Activity.RESULT_OK || uri == null || args == null) {
            invoke.reject("No folder was picked.")
            return
        }
        try {
            activity.contentResolver.takePersistableUriPermission(
                uri, Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
            )
        } catch (e: Exception) {
            // Still usable this once.
        }
        activity.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putString(CLAUDE_FOLDER, uri.toString()).apply()
        writeAll(invoke, uri, args)
    }

    private fun canWrite(tree: String): Boolean =
        activity.contentResolver.persistedUriPermissions.any { it.uri.toString() == tree && it.isWritePermission }

    private fun nameOf(uri: Uri): String? = try {
        activity.contentResolver.query(uri, arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst()) it.getString(0) else null
        }
    } catch (e: Exception) { null }

    /// A MIME type the folder's provider will not "fix" by adding a second
    /// extension (it would turn "notes.md" into "notes.md.txt").
    private fun safeMime(name: String, mime: String): String {
        val ext = name.substringAfterLast('.', "").lowercase()
        val known = MimeTypeMap.getSingleton().getExtensionFromMimeType(mime)
        return if (known == ext) mime else "application/octet-stream"
    }

    private fun writeAll(invoke: Invoke, tree: Uri, args: SaveFolderArgs) {
        Thread {
            try {
                val resolver = activity.contentResolver
                val parent = DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree))
                val folder = DocumentsContract.createDocument(resolver, parent, DocumentsContract.Document.MIME_TYPE_DIR, args.folder)
                    ?: throw Exception("the folder could not be made")
                var written = 0L
                for (i in args.paths.indices) {
                    val doc = DocumentsContract.createDocument(resolver, folder, safeMime(args.names[i], args.mimes[i]), args.names[i])
                        ?: throw Exception("${args.names[i]} could not be made")
                    resolver.openOutputStream(doc, "w")?.use { out ->
                        FileInputStream(args.paths[i]).use { it.copyTo(out) }
                    } ?: throw Exception("${args.names[i]} could not be written")
                    // Read the size back to make sure it arrived whole.
                    val size = resolver.openFileDescriptor(doc, "r")?.use { it.statSize } ?: -1L
                    if (size != File(args.paths[i]).length()) throw Exception("${args.names[i]} did not arrive whole")
                    written += size
                }
                val res = JSObject()
                res.put("folder", nameOf(folder) ?: args.folder)
                res.put("parent", nameOf(parent) ?: "")
                res.put("count", args.paths.size)
                res.put("bytes", written)
                invoke.resolve(res)
            } catch (e: Exception) {
                invoke.reject("Could not save: ${e.message}")
            }
        }.start()
    }

    /// Puts text on the clipboard, to paste into any chat.
    @Command
    fun copyText(invoke: Invoke) {
        val args = invoke.parseArgs(CopyArgs::class.java)
        try {
            val cm = activity.getSystemService(ClipboardManager::class.java)
            cm.setPrimaryClip(ClipData.newPlainText(args.label, args.text))
            invoke.resolve(JSObject())
        } catch (e: Exception) {
            invoke.reject("Could not copy: ${e.message}")
        }
    }
}
