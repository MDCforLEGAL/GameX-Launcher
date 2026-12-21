package com.gamex.launcher

import android.app.Activity
import android.graphics.Typeface
import android.os.Bundle
import android.util.TypedValue
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/**
 * First screen of the launcher: shows the Rust build string and the game
 * profiles that the Rust code loaded from the app folder.
 *
 * The full game library UI comes in a later milestone. This screen exists so
 * the release workflow produces a working APK that proves the JNI link.
 */
class MainActivity : Activity() {

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        val body = TextView(this).apply {
            setPadding(48, 64, 48, 64)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
            typeface = Typeface.MONOSPACE
            text = buildReport()
        }

        setContentView(
            ScrollView(this).apply {
                addView(
                    body,
                    LinearLayout.LayoutParams.MATCH_PARENT,
                    LinearLayout.LayoutParams.WRAP_CONTENT
                )
            }
        )
    }

    private fun buildReport(): String {
        val report = StringBuilder()
        report.appendLine("GameX Launcher")
        report.appendLine("Fair-play HUD. No memory access, no input automation.")
        report.appendLine()

        val version = try {
            NativeBridge.nativeVersion()
        } catch (error: Throwable) {
            "native library not loaded (${error.javaClass.simpleName})"
        }
        report.appendLine("Core: $version")

        if (!version.startsWith("GameX core")) {
            report.appendLine()
            report.appendLine("Build the Rust library for this device ABI first:")
            report.appendLine("cargo ndk -t arm64-v8a -o ./android/app/src/main/jniLibs build --release")
            return report.toString()
        }

        val profileDir = File(filesDir, "profiles")
        report.appendLine("Profiles bundled: ${copyBundledProfiles(profileDir)}")
        report.appendLine()

        val json = try {
            NativeBridge.nativeProfilesJson(profileDir.absolutePath)
        } catch (error: Throwable) {
            report.appendLine("Profile load failed: ${error.message}")
            return report.toString()
        }

        report.appendLine("Loaded games:")
        report.append(describeProfiles(json))
        return report.toString()
    }

    /** Copy the profile files from the APK assets into app storage. */
    private fun copyBundledProfiles(target: File): Int {
        if (!target.exists() && !target.mkdirs()) {
            return 0
        }
        var count = 0
        val names = assets.list("") ?: return 0
        for (name in names) {
            if (!name.endsWith(".json")) continue
            runCatching {
                assets.open(name).use { input ->
                    File(target, name).outputStream().use { output -> input.copyTo(output) }
                }
                count++
            }
        }
        return count
    }

    /** Turn the JSON from Rust into readable lines. */
    private fun describeProfiles(json: String): String {
        val text = StringBuilder()
        val trimmed = json.trimStart()

        runCatching {
            if (trimmed.startsWith("[")) {
                appendProfiles(JSONArray(json), text)
            } else {
                val root = JSONObject(json)
                root.optString("error").takeIf { it.isNotEmpty() }?.let {
                    text.appendLine("- error: $it")
                }
                root.optJSONArray("errors")?.let { errors ->
                    for (index in 0 until errors.length()) {
                        text.appendLine("- warning: ${errors.optString(index)}")
                    }
                }
                root.optJSONArray("profiles")?.let { appendProfiles(it, text) }
            }
        }.onFailure {
            text.appendLine(json)
        }

        if (text.isEmpty()) {
            text.appendLine("- no profiles found")
        }
        return text.toString()
    }

    private fun appendProfiles(list: JSONArray, text: StringBuilder) {
        for (index in 0 until list.length()) {
            val profile = list.optJSONObject(index) ?: continue
            text.appendLine(
                "- ${profile.optString("display_name", "?")} " +
                    "(${profile.optString("package_name", "?")})"
            )
        }
    }
}
