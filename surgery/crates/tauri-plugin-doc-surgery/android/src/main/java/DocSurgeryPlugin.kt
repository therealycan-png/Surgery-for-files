// Android side of the doc-surgery plugin. It only reads metadata the Rust
// side cannot get on its own; all document work happens in Rust.

package app.surgeryforfiles.docsurgery

import android.app.Activity
import android.net.Uri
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

@TauriPlugin
class DocSurgeryPlugin(private val activity: Activity) : Plugin(activity) {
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
}
