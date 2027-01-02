package ink.papercraft.app

import android.app.Activity
import android.content.BroadcastReceiver
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.res.Configuration
import android.database.ContentObserver
import android.database.Cursor
import android.hardware.input.InputManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.CancellationSignal
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.print.PageRange
import android.print.PrintAttributes
import android.print.PrintDocumentAdapter
import android.print.PrintDocumentInfo
import android.print.PrintManager
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.text.InputType
import android.util.Base64
import android.util.Log
import android.view.Display
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContract
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.google.androidgamesdk.GameActivity
import com.google.androidgamesdk.gametextinput.State
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.IOException
import java.io.OutputStream
import java.security.KeyStore
import java.util.Collections
import java.util.concurrent.CountDownLatch
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import kotlin.math.max
import kotlin.math.min

class MainActivity : GameActivity() {

    private data class CreateDocumentRequest(
        val mimeType: String,
        val suggestedName: String,
    )

    private data class PendingSaveRequest(
        val mimeType: String,
        val suggestedName: String,
        val stagedPath: String,
    ) {
        fun toJson(): JSONObject = JSONObject()
            .put("mimeType", mimeType)
            .put("suggestedName", suggestedName)
            .put("stagedPath", stagedPath)

        companion object {
            fun fromJson(obj: JSONObject?): PendingSaveRequest? {
                if (obj == null) return null
                val path = obj.optString("stagedPath", "")
                if (path.isBlank()) return null
                val mime = obj.optString("mimeType", "application/octet-stream")
                val name = obj.optString("suggestedName", "Quick_Notes")
                return PendingSaveRequest(mime, name, path)
            }
        }
    }

    private data class QueuedFileResult(
        val cancelled: Boolean,
        val message: String,
    )

    private data class QueuedStagedImport(
        val name: String,
        val stagedPath: String,
        val isExternal: Boolean,
    )

    private data class QueuedFolderResult(
        val cancelled: Boolean,
        val treeUri: String,
        val displayLabel: String,
        val error: String,
    )

    private class CreateDocumentWithMimeContract :
        ActivityResultContract<CreateDocumentRequest, Uri?>() {
        override fun createIntent(context: Context, input: CreateDocumentRequest): Intent {
            val concreteMime = input.mimeType
                .trim()
                .takeIf { it.isNotEmpty() && it != "*/*" }
                ?: "application/octet-stream"
            val title = input.suggestedName.ifBlank { "Quick_Notes" }
            return Intent(Intent.ACTION_CREATE_DOCUMENT)
                .addCategory(Intent.CATEGORY_OPENABLE)
                .setType(concreteMime)
                .putExtra(Intent.EXTRA_TITLE, title)
        }

        override fun parseResult(resultCode: Int, intent: Intent?): Uri? {
            return if (resultCode == Activity.RESULT_OK) intent?.data else null
        }
    }

    companion object {
        private const val MAX_READ_BYTES = 128L * 1024L * 1024L
        private const val MAX_PACKAGE_IMPORT_BYTES = 512L * 1024L * 1024L
        private const val ACTION_HISTORICAL_MOVE = -2
        private const val IME_SESSION_FLAG_PASSWORD = 1
        private const val IME_SESSION_FLAG_MULTILINE = 2
        private const val KEY_ACTIVE_SAVE_JSON = "active_save_json"
        private const val KEY_PENDING_SAVE_QUEUE_JSON = "pending_save_queue_json"
        private const val PREFS_PENDING_EXPORTS = "papercraft_pending_exports"
        private const val PENDING_EXPORT_PREFIX = "pending_export_"
        private const val PENDING_EXPORTS_DIR = "pending_exports"
        private const val PENDING_IMPORTS_DIR = "pending_imports"
        private const val STALE_STAGE_MAX_AGE_MS = 30L * 60L * 1000L
        private const val TAG_STYLUS = "PaperCraftStylus"
        private val fileIoExecutor: ExecutorService = Executors.newFixedThreadPool(2)
        private val stageSeq = AtomicLong(1L)
        private val inFlightWritePaths: MutableSet<String> = Collections.synchronizedSet(HashSet())
        private const val SAF_TEMP_SUFFIX = ".pcraft_saf_tmp"
        private const val SAF_BACKUP_SUFFIX = ".pcraft_saf_bak"
        private const val SAF_LOCAL_EXTERNAL_AUTHORITY = "com.android.externalstorage.documents"
        private const val SAF_LOCAL_DOWNLOADS_AUTHORITY = "com.android.providers.downloads.documents"
        private const val SAF_STARTUP_REFRESH_TIMEOUT_MS = 2_500L
        private const val SAF_FOLLOWUP_RECHECK_DELAY_MS = 1_800L
        private const val SAF_RESUME_DEBOUNCE_MS = 1_500L
        private val safTreeLock = Any()
        private val safRefreshExecutor: ScheduledExecutorService =
            Executors.newSingleThreadScheduledExecutor()
        private val safTimeoutExecutor: ScheduledExecutorService =
            Executors.newSingleThreadScheduledExecutor()
        private val pendingNativeLock = Any()
        private val pendingFileResults = ArrayDeque<QueuedFileResult>()
        private val pendingStagedImports = ArrayDeque<QueuedStagedImport>()
        private val pendingFolderResults = ArrayDeque<QueuedFolderResult>()
        @Volatile
        private var activeInstance: MainActivity? = null

        private fun postFolderResult(
            cancelled: Boolean,
            treeUri: String,
            displayLabel: String,
            error: String,
        ) {
            val instance = activeInstance
            if (instance != null && !instance.activityDestroyed && instance.rustBridgeReady) {
                try {
                    instance.nativeOnFolderPicked(cancelled, treeUri, displayLabel, error)
                } catch (_: UnsatisfiedLinkError) {
                }
            } else {
                synchronized(pendingNativeLock) {
                    pendingFolderResults.addLast(
                        QueuedFolderResult(cancelled, treeUri, displayLabel, error),
                    )
                }
            }
        }

        private fun postFileResult(cancelled: Boolean, message: String) {
            val instance = activeInstance
            if (instance != null && !instance.activityDestroyed && instance.rustBridgeReady) {
                try {
                    instance.nativeOnFileResult(cancelled, message)
                } catch (_: UnsatisfiedLinkError) {
                }
            } else {
                synchronized(pendingNativeLock) {
                    pendingFileResults.addLast(QueuedFileResult(cancelled, message))
                }
            }
        }

        private fun postStagedImport(name: String, stagedPath: String, isExternal: Boolean) {
            val instance = activeInstance
            if (instance != null && !instance.activityDestroyed && instance.rustBridgeReady) {
                try {
                    instance.nativeOnFileStagedOpened(name, stagedPath, isExternal)
                } catch (_: UnsatisfiedLinkError) {
                    deleteFileQuietly(stagedPath)
                }
            } else {
                synchronized(pendingNativeLock) {
                    pendingStagedImports.addLast(QueuedStagedImport(name, stagedPath, isExternal))
                }
            }
        }

        private fun deleteFileQuietly(path: String?) {
            if (path.isNullOrBlank()) return
            try {
                File(path).delete()
            } catch (_: Throwable) {
            }
        }

        private fun formatByteCount(bytes: Long): String {
            return when {
                bytes >= 1024L * 1024L ->
                    String.format(java.util.Locale.US, "%.1f MB", bytes / (1024.0 * 1024.0))
                bytes >= 1024L ->
                    String.format(java.util.Locale.US, "%.1f KB", bytes / 1024.0)
                else -> "$bytes bytes"
            }
        }
        private const val ACTION_HONOR_STYLUS_DOUBLE_CLICK =
            "com.hihonor.stylus.action.STYLUS_DOUBLE_CLICK"
        private const val ACTION_HONOR_STYLUS_DOUBLE_CLICK_ALT =
            "com.honor.stylus.action.STYLUS_DOUBLE_CLICK"
        private const val ACTION_HONOR_STYLUS_BUTTON_DOUBLE_PRESSED =
            "com.hihonor.stylus.action.BUTTON_DOUBLE_PRESSED"
        private const val ACTION_HONOR_STYLUS_CLICK =
            "com.hihonor.stylus.action.STYLUS_CLICK"
        private const val ACTION_HONOR_STYLUS_SINGLE_CLICK =
            "com.hihonor.stylus.action.STYLUS_SINGLE_CLICK"
        private const val ACTION_HUAWEI_STYLUS_DOUBLE_CLICK =
            "com.huawei.stylus.action.BUTTON_DOUBLE_PRESSED"
        private const val KEYCODE_CAMERA = 27
        private const val KEYCODE_MEDIA_PLAY_PAUSE = 85
        private const val KEYCODE_MEDIA_NEXT = 87
        private const val KEYCODE_MEDIA_PREVIOUS = 88
        private const val KEYCODE_MEDIA_FAST_FORWARD = 90
        private const val KEYCODE_BUTTON_A = 96
        private const val KEYCODE_BUTTON_Z = 101
        private const val KEYCODE_FORWARD = 125
        private const val KEYCODE_F1 = 131
        private const val KEYCODE_F12 = 142
        private const val KEYCODE_PROG_RED = 183
        private const val KEYCODE_PROG_BLUE = 186
        private const val KEYCODE_BUTTON_1 = 188
        private const val KEYCODE_BUTTON_2 = 189
        private const val KEYCODE_BUTTON_16 = 203
        private const val KEYCODE_ASSIST = 219
        private const val KEYCODE_TV_SATELLITE_SERVICE = 240
        private const val KEYCODE_STYLUS_BUTTON_PRIMARY = 308
        private const val KEYCODE_STYLUS_BUTTON_SECONDARY = 309
        private const val KEYCODE_STYLUS_BUTTON_TERTIARY = 310
        private const val KEYCODE_STYLUS_BUTTON_TAIL = 311
        private const val KEYCODE_F13 = 326
        private const val KEYCODE_F18 = 331
        private const val KEYCODE_F24 = 337
        private const val KEYCODE_OEM_STYLUS_DOUBLE_TAP = 718
        private const val SCAN_BTN_SIDE = 275
        private const val SCAN_BTN_EXTRA = 276
        private const val SCAN_LINUX_DIGI_TOOL_MIN = 320
        private const val SCAN_LINUX_DIGI_TOOL_MAX = 335
        private const val SCAN_BTN_TOOL_RUBBER = 321
        private const val SCAN_BTN_STYLUS3 = 329
        private const val SCAN_BTN_STYLUS = 331
        private const val SCAN_BTN_STYLUS2 = 332
        private const val SCAN_OEM_STYLUS_DOUBLE_TAP = 718
        private const val TOOL_TYPE_PALM = 5
        private const val MOTION_FLAG_SOURCE_TOUCHPAD = 0x40000000
        private const val MOTION_FLAG_SOURCE_TRACKPOINT = 0x20000000
        private const val EXPLICIT_STYLUS_BUTTON_MASK =
            MotionEvent.BUTTON_STYLUS_PRIMARY or MotionEvent.BUTTON_STYLUS_SECONDARY
        private val STYLUS_BUTTON_KEY_CODES = intArrayOf(
            KEYCODE_STYLUS_BUTTON_PRIMARY,
            KEYCODE_STYLUS_BUTTON_SECONDARY,
            KEYCODE_STYLUS_BUTTON_TERTIARY,
            KEYCODE_STYLUS_BUTTON_TAIL,
        )

        init {
            System.loadLibrary("papercraft_android")
        }
    }

    private class UnsupportedExternalFileException(message: String) : IllegalArgumentException(
        message,
    ) {
        companion object {
            fun unsupported(displayName: String): UnsupportedExternalFileException =
                UnsupportedExternalFileException(
                    "Unsupported file \"$displayName\". PaperCraft opens .pcraft, .pcraftpkg, and .pdf files.",
                )

            fun encryptedSynced(): UnsupportedExternalFileException =
                UnsupportedExternalFileException(
                    "This file is encrypted for a synced PaperCraft account and cannot be opened or imported directly. Open that account in PaperCraft and use Export (.pcraft, PDF, images, or a full .pcraftpkg backup).",
                )
        }
    }

    @Volatile
    private var rustBridgeReady: Boolean = false

    @Volatile
    private var activityDestroyed: Boolean = false

    @Volatile
    private var pendingExternalUri: Uri? = null

    @Volatile
    private var pendingExternalStorageChanged: Boolean = false

    private val safObserverLock = Any()

    @Volatile
    private var observedSafTreeUri: String? = null

    @Volatile
    private var lastSafRefreshUptimeMs: Long = 0L

    private var safContentObserver: ContentObserver? = null
    private val observedSafUris = HashSet<Uri>()
    private var lastObservedSafFingerprint: String? = null
    private var pendingSafFollowup: ScheduledFuture<*>? = null
    private val safObserverGeneration = AtomicLong(0L)
    private val safObserverNotifiedGen = AtomicLong(0L)

    @Volatile
    private var activeImeSessionGen: Long = 0L

    private var suppressTextInputCallback: Boolean = false
    private var imeEditorInfoInitialized: Boolean = false
    private var lastImeInputType: Int = 0
    private var lastImeActionId: Int = 0
    private var lastImeOptions: Int = 0
    private var imeVisibleInActiveSession: Boolean = false
    private var activeImeSessionStartedUptimeMs: Long = 0L
    @Volatile
    private var lastRawImeVisible: Boolean = false

    private var activeSaveRequest: PendingSaveRequest? = null
    private val pendingSaveQueue = ArrayDeque<PendingSaveRequest>()

    @Volatile
    private var smallestScreenWidthDp: Int = 0

    @Volatile
    private var fullscreenEnabled: Boolean = false

    private var lastInsetsDp: FloatArray = floatArrayOf(0f, 0f, 0f, 0f, 0f)
    private var insetsSentToNative: Boolean = false
    private val contentOrigin: IntArray = IntArray(2)
    private var pendingDocumentExtensions: Set<String> = emptySet()

    private lateinit var openDocLauncher: ActivityResultLauncher<Array<String>>
    private lateinit var openMultipleDocsLauncher: ActivityResultLauncher<Array<String>>
    private lateinit var pickImageLauncher: ActivityResultLauncher<PickVisualMediaRequest>
    private lateinit var createDocLauncher: ActivityResultLauncher<CreateDocumentRequest>
    private lateinit var openFolderLauncher: ActivityResultLauncher<Uri?>

    private val inputListener = object : InputManager.InputDeviceListener {
        override fun onInputDeviceAdded(deviceId: Int) = dispatchStylusDeviceInventory()
        override fun onInputDeviceRemoved(deviceId: Int) = dispatchStylusDeviceInventory()
        override fun onInputDeviceChanged(deviceId: Int) = dispatchStylusDeviceInventory()
    }

    private var trackingBackKey: Boolean = false

    private val backPressedCallback = object : OnBackPressedCallback(false) {
        override fun handleOnBackPressed() {
            if (rustBridgeReady && !activityDestroyed) {
                safeNativeCall { nativeOnBackPressed() }
            } else {
                performDefaultSystemBack()
            }
        }
    }

    private fun handleBackKeyEvent(event: KeyEvent): Boolean {
        if (event.keyCode != KeyEvent.KEYCODE_BACK) {
            return false
        }
        when (event.action) {
            KeyEvent.ACTION_DOWN -> {
                if (event.repeatCount == 0) {
                    trackingBackKey = !event.isCanceled
                }
            }
            KeyEvent.ACTION_UP -> {
                val shouldTrigger = trackingBackKey && !event.isCanceled
                trackingBackKey = false
                if (shouldTrigger && !activityDestroyed) {
                    onBackPressedDispatcher.onBackPressed()
                }
            }
            else -> {
                trackingBackKey = false
            }
        }
        return true
    }

    private var stylusActionReceiverRegistered: Boolean = false
    private var lastLoggedMotionButtonState: Int = 0
    private var lastLoggedStylusEraserTool: Boolean = false

    private val stylusActionReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            if (activityDestroyed || !rustBridgeReady) return
            val action = intent?.action ?: return
            if (action == ACTION_HONOR_STYLUS_DOUBLE_CLICK ||
                action == ACTION_HONOR_STYLUS_DOUBLE_CLICK_ALT ||
                action == ACTION_HONOR_STYLUS_BUTTON_DOUBLE_PRESSED ||
                action == ACTION_HONOR_STYLUS_CLICK ||
                action == ACTION_HONOR_STYLUS_SINGLE_CLICK ||
                action == ACTION_HUAWEI_STYLUS_DOUBLE_CLICK
            ) {
                val extras = intent.extras?.keySet()?.joinToString(",") ?: ""
                Log.d(TAG_STYLUS, "broadcast action=$action extras=$extras")
                safeNativeCall {
                    nativeOnStylusTapGesture(0, SystemClock.uptimeMillis())
                }
            }
        }
    }

    private external fun nativeOnStylusSample(
        xPx: Float,
        yPx: Float,
        pressure: Float,
        tiltRad: Float,
        orientationRad: Float,
        distance: Float,
        pointerId: Int,
        action: Int,
        toolType: Int,
        buttonState: Int,
        actionButton: Int,
        flags: Int,
        pointerCount: Int,
        eventTimeMs: Long,
    )

    private external fun nativeOnStylusKeyEvent(
        keyCode: Int,
        scanCode: Int,
        action: Int,
        repeatCount: Int,
        canceled: Boolean,
        fromStylusSource: Boolean,
        downTimeMs: Long,
        eventTimeMs: Long,
    ): Boolean

    private external fun nativeOnStylusTapGesture(
        buttonIndex: Int,
        eventTimeMs: Long,
    )

    private external fun nativeOnInputReset()

    private external fun nativeOnInsetsChanged(
        top: Float,
        bottom: Float,
        left: Float,
        right: Float,
        imeBottom: Float,
    )

    private external fun nativeOnDisplayMetricsChanged(smallestScreenWidthDp: Int)

    private external fun nativeOnBackPressed()

    private external fun nativeOnLifecycleFlush()

    private external fun nativeOnExternalStorageChanged()

    private external fun nativeOnFileStagedOpened(
        name: String,
        stagedPath: String,
        isExternal: Boolean,
    )

    private external fun nativeOnFileBatchStarted(count: Int)

    private external fun nativeOnFileBatchFinished()

    private external fun nativeOnFileResult(cancelled: Boolean, message: String)

    private external fun nativeOnFolderPicked(
        cancelled: Boolean,
        treeUri: String,
        displayLabel: String,
        error: String,
    )

    private external fun nativeOnStylusDevicesChanged(summaryCsv: String)

    private external fun nativeOnTextInputState(
        sessionGen: Long,
        text: String,
        selectionStart: Int,
        selectionEnd: Int,
        dismissed: Boolean,
    )

    private external fun nativeOnEditorAction(sessionGen: Long, action: Int)

    override fun onCreate(savedInstanceState: Bundle?) {
        activeInstance = this
        WindowCompat.setDecorFitsSystemWindows(window, false)
        restorePendingSaveState(savedInstanceState)
        registerActivityResultLaunchers()
        smallestScreenWidthDp = resolveSmallestScreenWidthDp(resources.configuration)
        super.onCreate(savedInstanceState)
        WindowCompat.setDecorFitsSystemWindows(window, false)

        ViewCompat.setOnApplyWindowInsetsListener(window.decorView) { _, windowInsets ->
            val sysBars = windowInsets.getInsets(
                WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout(),
            )
            val ime = windowInsets.getInsets(WindowInsetsCompat.Type.ime())
            val rawImeVisible = ime.bottom > 0
            lastRawImeVisible = rawImeVisible
            if (rawImeVisible) {
                imeVisibleInActiveSession = true
            }
            val contentView = findViewById<View>(android.R.id.content)
            var alreadyShrunkBottomPx = 0
            if (contentView != null && window.decorView.height > 0 && contentView.height > 0) {
                contentView.getLocationInWindow(contentOrigin)
                val contentBottom = contentOrigin[1] + contentView.height
                alreadyShrunkBottomPx = max(0, window.decorView.height - contentBottom)
            }
            val density = max(resources.displayMetrics.density, 1.0f)
            val topDp = sysBars.top / density
            val rawBottomPx = max(sysBars.bottom, ime.bottom)
            val bottomDp = max(0, rawBottomPx - alreadyShrunkBottomPx) / density
            val leftDp = sysBars.left / density
            val rightDp = sysBars.right / density
            val imeDp = max(0, ime.bottom - alreadyShrunkBottomPx) / density
            val changed = !insetsSentToNative ||
                kotlin.math.abs(topDp - lastInsetsDp[0]) > 0.01f ||
                kotlin.math.abs(bottomDp - lastInsetsDp[1]) > 0.01f ||
                kotlin.math.abs(leftDp - lastInsetsDp[2]) > 0.01f ||
                kotlin.math.abs(rightDp - lastInsetsDp[3]) > 0.01f ||
                kotlin.math.abs(imeDp - lastInsetsDp[4]) > 0.01f
            lastInsetsDp = floatArrayOf(topDp, bottomDp, leftDp, rightDp, imeDp)
            if (rustBridgeReady && changed) {
                insetsSentToNative = true
                safeNativeCall {
                    nativeOnInsetsChanged(topDp, bottomDp, leftDp, rightDp, imeDp)
                }
            }
            windowInsets
        }

        onBackPressedDispatcher.addCallback(this, backPressedCallback)

        val im = getSystemService(Context.INPUT_SERVICE) as? InputManager
        im?.registerInputDeviceListener(inputListener, null)

        requestMaxRefreshRate()
        enableUnbufferedStylusDispatch()
        if (savedInstanceState == null) {
            queueIncomingIntent(intent)
            sweepStalePendingExports()
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        activeSaveRequest?.let { req ->
            outState.putString(KEY_ACTIVE_SAVE_JSON, req.toJson().toString())
        }
        if (pendingSaveQueue.isNotEmpty()) {
            outState.putString(KEY_PENDING_SAVE_QUEUE_JSON, encodePendingSaveQueue().toString())
        }
        persistPendingSaveState(syncCommit = false)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        queueIncomingIntent(intent)
    }

    override fun onResume() {
        super.onResume()
        registerStylusActionReceiver()
        requestMaxRefreshRate()
        enableUnbufferedStylusDispatch()
        if (fullscreenEnabled) {
            applyFullscreenState()
        }
        val activeTree = observedSafTreeUri
        if (rustBridgeReady && !activityDestroyed && activeTree != null) {
            val now = SystemClock.uptimeMillis()
            if (now - lastSafRefreshUptimeMs >= SAF_RESUME_DEBOUNCE_MS) {
                safTriggerAsyncResumeRefresh(activeTree)
            }
        }
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) {
            registerStylusActionReceiver()
            requestMaxRefreshRate()
            if (fullscreenEnabled) {
                applyFullscreenState()
            }
        } else {
            trackingBackKey = false
            unregisterStylusActionReceiver()
            lastLoggedMotionButtonState = 0
            lastLoggedStylusEraserTool = false
            if (rustBridgeReady) {
                safeNativeCall { nativeOnInputReset() }
            }
        }
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        smallestScreenWidthDp = resolveSmallestScreenWidthDp(newConfig)
        if (rustBridgeReady) {
            safeNativeCall { nativeOnDisplayMetricsChanged(smallestScreenWidthDp) }
        }
        requestMaxRefreshRate()
    }

    override fun onDestroy() {
        activityDestroyed = true
        trackingBackKey = false
        if (activeInstance === this) {
            activeInstance = null
        }
        pendingExternalUri = null
        pendingExternalStorageChanged = false
        safClearTreeObserver()
        unregisterStylusActionReceiver()
        val im = getSystemService(Context.INPUT_SERVICE) as? InputManager
        im?.unregisterInputDeviceListener(inputListener)
        // Do not delete staged export files or shut down the process-wide fileIoExecutor here:
        // Android may destroy and recreate this Activity while DocumentsUI is open or while a
        // background SAF copy is actively streaming bytes to disk.
        super.onDestroy()
    }

    override fun onPause() {
        trackingBackKey = false
        unregisterStylusActionReceiver()
        lastLoggedMotionButtonState = 0
        lastLoggedStylusEraserTool = false
        if (rustBridgeReady) {
            safeNativeCall {
                nativeOnInputReset()
                nativeOnLifecycleFlush()
            }
        }
        super.onPause()
    }

    private fun registerStylusActionReceiver() {
        if (stylusActionReceiverRegistered || activityDestroyed) return
        val filter = IntentFilter().apply {
            addAction(ACTION_HONOR_STYLUS_DOUBLE_CLICK)
            addAction(ACTION_HONOR_STYLUS_DOUBLE_CLICK_ALT)
            addAction(ACTION_HONOR_STYLUS_BUTTON_DOUBLE_PRESSED)
            addAction(ACTION_HONOR_STYLUS_CLICK)
            addAction(ACTION_HONOR_STYLUS_SINGLE_CLICK)
            addAction(ACTION_HUAWEI_STYLUS_DOUBLE_CLICK)
        }
        try {
            ContextCompat.registerReceiver(
                this,
                stylusActionReceiver,
                filter,
                ContextCompat.RECEIVER_EXPORTED,
            )
            stylusActionReceiverRegistered = true
            Log.d(TAG_STYLUS, "receiver registered")
        } catch (t: Throwable) {
            Log.d(TAG_STYLUS, "receiver register failed: ${t.message}")
        }
    }

    private fun unregisterStylusActionReceiver() {
        if (!stylusActionReceiverRegistered) return
        try {
            unregisterReceiver(stylusActionReceiver)
        } catch (_: Throwable) {
        } finally {
            stylusActionReceiverRegistered = false
        }
    }

    override fun onStop() {
        if (rustBridgeReady) {
            safeNativeCall { nativeOnLifecycleFlush() }
        }
        super.onStop()
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (handleBackKeyEvent(event)) {
            return true
        }
        if (rustBridgeReady && maybeForwardStylusKeyEvent(event)) {
            return true
        }
        return super.dispatchKeyEvent(event)
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        if (handleBackKeyEvent(event)) {
            return true
        }
        return super.onKeyDown(keyCode, event)
    }

    override fun onKeyUp(keyCode: Int, event: KeyEvent): Boolean {
        if (handleBackKeyEvent(event)) {
            return true
        }
        return super.onKeyUp(keyCode, event)
    }

    override fun dispatchTouchEvent(ev: MotionEvent): Boolean {
        maybeRequestUnbufferedDispatch(ev)
        if (rustBridgeReady) {
            forwardMotionEvent(ev)
        }
        return super.dispatchTouchEvent(ev)
    }

    override fun dispatchGenericMotionEvent(ev: MotionEvent): Boolean {
        maybeRequestUnbufferedDispatch(ev)
        if (rustBridgeReady && forwardMotionEvent(ev)) {
            return true
        }
        return super.dispatchGenericMotionEvent(ev)
    }

    fun getSmallestScreenWidthDp(): Int {
        val current = smallestScreenWidthDp
        if (current > 0) return current
        val resolved = resolveSmallestScreenWidthDp(resources.configuration)
        smallestScreenWidthDp = resolved
        return resolved
    }

    private fun resolveSmallestScreenWidthDp(config: Configuration): Int {
        if (config.smallestScreenWidthDp > 0 &&
            config.smallestScreenWidthDp != Configuration.SMALLEST_SCREEN_WIDTH_DP_UNDEFINED
        ) {
            return config.smallestScreenWidthDp
        }
        val dm = resources.displayMetrics
        val density = max(dm.density, 1.0f)
        return (min(dm.widthPixels, dm.heightPixels) / density).toInt()
    }

    fun onRustBridgeReady() {
        activeInstance = this
        rustBridgeReady = true
        smallestScreenWidthDp = resolveSmallestScreenWidthDp(resources.configuration)
        drainPendingNativeEvents()
        val deferredUri = pendingExternalUri
        pendingExternalUri = null
        if (deferredUri != null) {
            dispatchExternalUri(deferredUri)
        }
        if (pendingExternalStorageChanged) {
            pendingExternalStorageChanged = false
            safeNativeCall { nativeOnExternalStorageChanged() }
        }
        runOnUiThread {
            val ins = lastInsetsDp
            insetsSentToNative = true
            safeNativeCall {
                nativeOnInsetsChanged(ins[0], ins[1], ins[2], ins[3], ins[4])
                nativeOnDisplayMetricsChanged(smallestScreenWidthDp)
            }
            dispatchStylusDeviceInventory()
            ViewCompat.requestApplyInsets(window.decorView)
        }
    }

    private fun drainPendingNativeEvents() {
        val results = ArrayList<QueuedFileResult>()
        val imports = ArrayList<QueuedStagedImport>()
        val folders = ArrayList<QueuedFolderResult>()
        synchronized(pendingNativeLock) {
            while (pendingFileResults.isNotEmpty()) {
                pendingFileResults.removeFirstOrNull()?.let { results.add(it) }
            }
            while (pendingStagedImports.isNotEmpty()) {
                pendingStagedImports.removeFirstOrNull()?.let { imports.add(it) }
            }
            while (pendingFolderResults.isNotEmpty()) {
                pendingFolderResults.removeFirstOrNull()?.let { folders.add(it) }
            }
        }
        for (res in results) {
            safeNativeCall { nativeOnFileResult(res.cancelled, res.message) }
        }
        for (imp in imports) {
            safeNativeCall {
                nativeOnFileStagedOpened(imp.name, imp.stagedPath, imp.isExternal)
            }
        }
        for (folder in folders) {
            safeNativeCall {
                nativeOnFolderPicked(
                    folder.cancelled,
                    folder.treeUri,
                    folder.displayLabel,
                    folder.error,
                )
            }
        }
    }

    fun setFullscreen(enabled: Boolean) {
        fullscreenEnabled = enabled
        runOnUiThread {
            applyFullscreenState()
        }
    }

    fun setSystemBackEnabled(enabled: Boolean) {
        runOnUiThread {
            if (activityDestroyed) return@runOnUiThread
            backPressedCallback.isEnabled = enabled
        }
    }

    fun performDefaultSystemBack() {
        runOnUiThread {
            if (activityDestroyed) return@runOnUiThread
            backPressedCallback.isEnabled = false
            try {
                if (!moveTaskToBack(true)) {
                    finish()
                }
            } catch (_: Throwable) {
                try {
                    finish()
                } catch (_: Throwable) {
                }
            }
        }
    }

    private fun applyFullscreenState() {
        try {
            val controller = WindowCompat.getInsetsController(window, window.decorView)
            if (fullscreenEnabled) {
                controller.systemBarsBehavior =
                    WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                controller.hide(WindowInsetsCompat.Type.systemBars())
            } else {
                controller.show(WindowInsetsCompat.Type.systemBars())
            }
            ViewCompat.requestApplyInsets(window.decorView)
        } catch (_: Throwable) {
        }
    }

    fun openDocumentPicker(mimeTypesCsv: String, extensionsCsv: String, allowMultiple: Boolean) {
        val mimes = mimeTypesCsv
            .split(',')
            .map { it.trim() }
            .filter { it.isNotEmpty() }
            .toTypedArray()
            .ifEmpty { arrayOf("*/*") }
        pendingDocumentExtensions = extensionsCsv
            .split(',')
            .map { it.trim().lowercase().removePrefix(".") }
            .filter { it.isNotEmpty() }
            .toSet()
        runOnUiThread {
            try {
                if (allowMultiple) {
                    openMultipleDocsLauncher.launch(mimes)
                } else {
                    openDocLauncher.launch(mimes)
                }
            } catch (t: Throwable) {
                if (rustBridgeReady) {
                    safeNativeCall {
                        nativeOnFileResult(false, "Error: Failed to open file picker (${t.message ?: "unknown"})")
                    }
                }
            }
        }
    }

    fun openImagePicker() {
        pendingDocumentExtensions = emptySet()
        runOnUiThread {
            try {
                pickImageLauncher.launch(
                    PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly),
                )
            } catch (t: Throwable) {
                if (rustBridgeReady) {
                    safeNativeCall {
                        nativeOnFileResult(false, "Error: Failed to open image picker (${t.message ?: "unknown"})")
                    }
                }
            }
        }
    }

    fun openFolderPicker() {
        runOnUiThread {
            try {
                openFolderLauncher.launch(null)
            } catch (t: Throwable) {
                postFolderResult(
                    false,
                    "",
                    "",
                    "Failed to open Android folder picker (${t.message ?: "unknown"}).",
                )
            }
        }
    }

    private data class SafChildDoc(
        val docId: String,
        val uri: Uri,
        val name: String,
        val mime: String,
        val size: Long,
        val lastModified: Long,
    ) {
        val isDir: Boolean
            get() = mime == DocumentsContract.Document.MIME_TYPE_DIR
    }

    private data class SafChildrenQueryResult(
        val children: List<SafChildDoc>,
        val loading: Boolean,
        val notificationUri: Uri?,
    )

    private fun safTreeRootDocId(treeUri: Uri): String {
        return DocumentsContract.getTreeDocumentId(treeUri)
    }

    private fun notifyExternalStorageChanged() {
        if (activityDestroyed) return
        if (rustBridgeReady) {
            safeNativeCall { nativeOnExternalStorageChanged() }
        } else {
            pendingExternalStorageChanged = true
        }
    }

    private fun safIsLikelyRemoteProvider(
        resolver: ContentResolver,
        treeUri: Uri,
        rootUri: Uri,
    ): Boolean {
        val authority = treeUri.authority?.lowercase() ?: ""
        if (authority.isNotEmpty() &&
            authority != SAF_LOCAL_EXTERNAL_AUTHORITY &&
            authority != SAF_LOCAL_DOWNLOADS_AUTHORITY
        ) {
            return true
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            try {
                resolver.query(
                    rootUri,
                    arrayOf(DocumentsContract.Document.COLUMN_FLAGS),
                    null,
                    null,
                    null,
                )?.use { cursor ->
                    if (cursor.moveToFirst()) {
                        val flagsIdx = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_FLAGS)
                        if (flagsIdx >= 0 && !cursor.isNull(flagsIdx)) {
                            val flags = cursor.getInt(flagsIdx)
                            if ((flags and DocumentsContract.Document.FLAG_SUPPORTS_REFRESH) != 0) {
                                return true
                            }
                        }
                    }
                }
            } catch (_: Throwable) {
            }
        }
        return false
    }

    private fun safEnsureTreeObserved(treeUri: Uri, extraNotifyUris: List<Uri> = emptyList()) {
        if (activityDestroyed) return
        val resolver = applicationContext.contentResolver
        val treeStr = treeUri.toString()
        val rootDocId = try {
            safTreeRootDocId(treeUri)
        } catch (_: Throwable) {
            return
        }
        val rootUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, rootDocId)
        val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, rootDocId)
        val desired = ArrayList<Uri>(2 + extraNotifyUris.size)
        desired.add(childrenUri)
        desired.add(rootUri)
        for (extra in extraNotifyUris) {
            if (!desired.contains(extra)) {
                desired.add(extra)
            }
        }

        synchronized(safObserverLock) {
            if (activityDestroyed) return
            val treeChanged = observedSafTreeUri != treeStr
            if (treeChanged) {
                pendingSafFollowup?.cancel(false)
                pendingSafFollowup = null
                safContentObserver?.let { prev ->
                    try {
                        resolver.unregisterContentObserver(prev)
                    } catch (_: Throwable) {
                    }
                }
                safContentObserver = null
                observedSafUris.clear()
                observedSafTreeUri = treeStr
                lastObservedSafFingerprint = null
                safObserverGeneration.incrementAndGet()
            }
            val currentGen = safObserverGeneration.get()
            val observer = safContentObserver ?: object : ContentObserver(null) {
                override fun onChange(selfChange: Boolean) {
                    if (activityDestroyed) return
                    safObserverNotifiedGen.set(currentGen)
                    notifyExternalStorageChanged()
                }
            }.also { safContentObserver = it }
            for (target in desired) {
                if (observedSafUris.contains(target)) continue
                try {
                    resolver.registerContentObserver(target, true, observer)
                    observedSafUris.add(target)
                } catch (_: Throwable) {
                }
            }
        }
    }

    private fun safClearTreeObserver() {
        val resolver = try {
            applicationContext.contentResolver
        } catch (_: Throwable) {
            null
        }
        synchronized(safObserverLock) {
            pendingSafFollowup?.cancel(false)
            pendingSafFollowup = null
            safContentObserver?.let { obs ->
                try {
                    resolver?.unregisterContentObserver(obs)
                } catch (_: Throwable) {
                }
            }
            safContentObserver = null
            observedSafUris.clear()
            observedSafTreeUri = null
            lastObservedSafFingerprint = null
            safObserverGeneration.incrementAndGet()
        }
    }

    private fun safComputeFingerprint(children: List<SafChildDoc>): String {
        val relevant = children
            .filter { child ->
                !child.isDir &&
                    !child.name.contains(SAF_TEMP_SUFFIX) &&
                    !child.name.contains(SAF_BACKUP_SUFFIX)
            }
            .sortedBy { it.name }
        val sb = StringBuilder(relevant.size * 48)
        for (child in relevant) {
            sb.append(child.name)
                .append('|')
                .append(child.size)
                .append('|')
                .append(child.lastModified)
                .append('\n')
        }
        return sb.toString()
    }

    private fun safReadChildrenFromCursor(treeUri: Uri, cursor: Cursor): List<SafChildDoc> {
        val out = ArrayList<SafChildDoc>()
        val idIdx = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_DOCUMENT_ID)
        val nameIdx = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_DISPLAY_NAME)
        val mimeIdx = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_MIME_TYPE)
        val sizeIdx = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_SIZE)
        val modIdx = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_LAST_MODIFIED)
        while (cursor.moveToNext()) {
            val docId = if (idIdx >= 0) cursor.getString(idIdx) else null
            val name = if (nameIdx >= 0) cursor.getString(nameIdx) else null
            if (docId.isNullOrBlank() || name.isNullOrBlank()) continue
            val mime = if (mimeIdx >= 0) cursor.getString(mimeIdx) ?: "" else ""
            val size = if (sizeIdx >= 0 && !cursor.isNull(sizeIdx)) cursor.getLong(sizeIdx).coerceAtLeast(0L) else 0L
            val mod = if (modIdx >= 0 && !cursor.isNull(modIdx)) cursor.getLong(modIdx) else 0L
            val uri = DocumentsContract.buildDocumentUriUsingTree(treeUri, docId)
            out.add(SafChildDoc(docId, uri, name, mime, size, mod))
        }
        return out
    }

    private fun safQueryChildrenWithMeta(
        resolver: ContentResolver,
        treeUri: Uri,
        parentDocId: String,
    ): SafChildrenQueryResult {
        val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, parentDocId)
        val projection = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
            DocumentsContract.Document.COLUMN_SIZE,
            DocumentsContract.Document.COLUMN_LAST_MODIFIED,
        )
        resolver.query(childrenUri, projection, null, null, null)?.use { cursor ->
            val loading = try {
                cursor.extras?.getBoolean(DocumentsContract.EXTRA_LOADING, false) == true
            } catch (_: Throwable) {
                false
            }
            val notifyUri = try {
                cursor.notificationUri
            } catch (_: Throwable) {
                null
            }
            return SafChildrenQueryResult(
                children = safReadChildrenFromCursor(treeUri, cursor),
                loading = loading,
                notificationUri = notifyUri,
            )
        }
        return SafChildrenQueryResult(emptyList(), loading = false, notificationUri = null)
    }

    private fun safAwaitLoadingCursor(
        resolver: ContentResolver,
        childrenUri: Uri,
        cursor: Cursor,
        deadlineMs: Long,
    ): Boolean {
        val remainingMs = deadlineMs - SystemClock.uptimeMillis()
        if (remainingMs <= 0L) return false
        val latch = CountDownLatch(1)
        val waitObserver = object : ContentObserver(null) {
            override fun onChange(selfChange: Boolean) {
                latch.countDown()
            }
        }
        val registeredUris = ArrayList<Uri>(2)
        var registeredOnCursor = false
        try {
            try {
                cursor.registerContentObserver(waitObserver)
                registeredOnCursor = true
            } catch (_: Throwable) {
            }
            val notifyUri = try {
                cursor.notificationUri
            } catch (_: Throwable) {
                null
            }
            val candidates = if (notifyUri != null && notifyUri != childrenUri) {
                listOf(childrenUri, notifyUri)
            } else {
                listOf(childrenUri)
            }
            for (u in candidates) {
                try {
                    resolver.registerContentObserver(u, true, waitObserver)
                    registeredUris.add(u)
                } catch (_: Throwable) {
                }
            }
            return try {
                latch.await(
                    remainingMs.coerceAtMost(SAF_STARTUP_REFRESH_TIMEOUT_MS),
                    TimeUnit.MILLISECONDS,
                )
            } catch (_: InterruptedException) {
                Thread.currentThread().interrupt()
                false
            }
        } finally {
            if (registeredOnCursor) {
                try {
                    cursor.unregisterContentObserver(waitObserver)
                } catch (_: Throwable) {
                }
            }
            if (registeredUris.isNotEmpty()) {
                try {
                    resolver.unregisterContentObserver(waitObserver)
                } catch (_: Throwable) {
                }
            }
        }
    }

    private fun safRefreshProviderWithBudget(
        resolver: ContentResolver,
        treeUri: Uri,
        rootDocId: String,
        deadlineMs: Long,
    ): Pair<Boolean, SafChildrenQueryResult> {
        val rootUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, rootDocId)
        val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, rootDocId)
        var refreshSupported = false
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val remainingMs = deadlineMs - SystemClock.uptimeMillis()
            if (remainingMs > 0L) {
                val cancelSignal = CancellationSignal()
                val timeoutTask = try {
                    safTimeoutExecutor.schedule(
                        { cancelSignal.cancel() },
                        remainingMs.coerceAtMost(SAF_STARTUP_REFRESH_TIMEOUT_MS),
                        TimeUnit.MILLISECONDS,
                    )
                } catch (_: Throwable) {
                    null
                }
                try {
                    refreshSupported = resolver.refresh(rootUri, null, cancelSignal)
                } catch (_: Throwable) {
                } finally {
                    timeoutTask?.cancel(false)
                }
            }
        }

        val projection = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
            DocumentsContract.Document.COLUMN_SIZE,
            DocumentsContract.Document.COLUMN_LAST_MODIFIED,
        )
        var latest = SafChildrenQueryResult(emptyList(), loading = false, notificationUri = null)
        for (attempt in 0 until 3) {
            var shouldRetry = false
            resolver.query(childrenUri, projection, null, null, null)?.use { cursor ->
                val loading = try {
                    cursor.extras?.getBoolean(DocumentsContract.EXTRA_LOADING, false) == true
                } catch (_: Throwable) {
                    false
                }
                val notifyUri = try {
                    cursor.notificationUri
                } catch (_: Throwable) {
                    null
                }
                if (notifyUri != null) {
                    safEnsureTreeObserved(treeUri, listOf(notifyUri))
                }
                val children = safReadChildrenFromCursor(treeUri, cursor)
                latest = SafChildrenQueryResult(children, loading, notifyUri)
                if (loading && attempt < 2 && SystemClock.uptimeMillis() < deadlineMs) {
                    shouldRetry = safAwaitLoadingCursor(resolver, childrenUri, cursor, deadlineMs)
                }
            }
            if (!shouldRetry) break
        }
        return Pair(refreshSupported, latest)
    }

    private fun safScheduleFollowupRecheck(
        treeUri: Uri,
        rootDocId: String,
        expectedGen: Long,
        baselineFingerprint: String,
    ) {
        synchronized(safObserverLock) {
            if (activityDestroyed || safObserverGeneration.get() != expectedGen) return
            pendingSafFollowup?.cancel(false)
            pendingSafFollowup = try {
                safRefreshExecutor.schedule(
                    {
                        if (activityDestroyed) return@schedule
                        if (safObserverGeneration.get() != expectedGen) return@schedule
                        if (safObserverNotifiedGen.get() == expectedGen) return@schedule
                        try {
                            val resolver = applicationContext.contentResolver
                            val fresh = safQueryChildrenWithMeta(resolver, treeUri, rootDocId)
                            fresh.notificationUri?.let {
                                safEnsureTreeObserved(treeUri, listOf(it))
                            }
                            val nextFp = safComputeFingerprint(fresh.children)
                            if (nextFp != baselineFingerprint) {
                                synchronized(safObserverLock) {
                                    if (safObserverGeneration.get() == expectedGen) {
                                        lastObservedSafFingerprint = nextFp
                                    }
                                }
                                notifyExternalStorageChanged()
                            }
                        } catch (_: Throwable) {
                        }
                    },
                    SAF_FOLLOWUP_RECHECK_DELAY_MS,
                    TimeUnit.MILLISECONDS,
                )
            } catch (_: Throwable) {
                null
            }
        }
    }

    private fun safTriggerAsyncResumeRefresh(treeUriStr: String) {
        lastSafRefreshUptimeMs = SystemClock.uptimeMillis()
        try {
            safRefreshExecutor.execute {
                if (activityDestroyed) return@execute
                try {
                    val treeUri = Uri.parse(treeUriStr)
                    val resolver = applicationContext.contentResolver
                    if (!safHasPersistedRwPermission(resolver, treeUri)) return@execute
                    val rootDocId = safTreeRootDocId(treeUri)
                    val rootUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, rootDocId)
                    safEnsureTreeObserved(treeUri)
                    if (safIsLikelyRemoteProvider(resolver, treeUri, rootUri)) {
                        val deadlineMs = SystemClock.uptimeMillis() + SAF_STARTUP_REFRESH_TIMEOUT_MS
                        val (_, latest) = safRefreshProviderWithBudget(
                            resolver,
                            treeUri,
                            rootDocId,
                            deadlineMs,
                        )
                        synchronized(safObserverLock) {
                            lastObservedSafFingerprint = safComputeFingerprint(latest.children)
                        }
                    }
                    notifyExternalStorageChanged()
                } catch (_: Throwable) {
                }
            }
        } catch (_: Throwable) {
        }
    }

    fun safRefreshTree(treeUriStr: String): Boolean {
        return try {
            val treeUri = Uri.parse(treeUriStr)
            val resolver = applicationContext.contentResolver
            if (!safHasPersistedRwPermission(resolver, treeUri)) {
                return false
            }
            val rootDocId = safTreeRootDocId(treeUri)
            val rootUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, rootDocId)
            safEnsureTreeObserved(treeUri)
            lastSafRefreshUptimeMs = SystemClock.uptimeMillis()
            if (!safIsLikelyRemoteProvider(resolver, treeUri, rootUri)) {
                return false
            }
            val deadlineMs = SystemClock.uptimeMillis() + SAF_STARTUP_REFRESH_TIMEOUT_MS
            val (refreshSupported, latest) = safRefreshProviderWithBudget(
                resolver,
                treeUri,
                rootDocId,
                deadlineMs,
            )
            val fp = safComputeFingerprint(latest.children)
            val gen = synchronized(safObserverLock) {
                lastObservedSafFingerprint = fp
                safObserverGeneration.get()
            }
            if (latest.loading || !refreshSupported) {
                safScheduleFollowupRecheck(treeUri, rootDocId, gen, fp)
            }
            true
        } catch (_: Throwable) {
            false
        }
    }

    private fun safQueryChildren(resolver: ContentResolver, treeUri: Uri, parentDocId: String): List<SafChildDoc> {
        return safQueryChildrenWithMeta(resolver, treeUri, parentDocId).children
    }

    private fun safResolveSubdirDocId(
        resolver: ContentResolver,
        treeUri: Uri,
        subdir: String,
        createIfMissing: Boolean,
    ): String? {
        val rootDocId = safTreeRootDocId(treeUri)
        val cleanSub = subdir.trim().trim('/')
        if (cleanSub.isEmpty()) return rootDocId
        val children = safQueryChildren(resolver, treeUri, rootDocId)
        children.firstOrNull { it.isDir && it.name == cleanSub }?.let { return it.docId }
        if (!createIfMissing) return null
        val rootUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, rootDocId)
        val created = DocumentsContract.createDocument(
            resolver,
            rootUri,
            DocumentsContract.Document.MIME_TYPE_DIR,
            cleanSub,
        ) ?: return null
        return DocumentsContract.getDocumentId(created)
    }

    private fun safRecoverOrphanedBackups(
        resolver: ContentResolver,
        treeUri: Uri,
        parentDocId: String,
    ): List<SafChildDoc> {
        val children = safQueryChildren(resolver, treeUri, parentDocId)
        val existingNames = children.map { it.name }.toHashSet()
        var recoveredAny = false
        for (child in children) {
            if (!child.isDir && child.name.endsWith(SAF_BACKUP_SUFFIX)) {
                val originalName = child.name.removeSuffix(SAF_BACKUP_SUFFIX)
                if (originalName.isNotEmpty() && !existingNames.contains(originalName)) {
                    try {
                        DocumentsContract.renameDocument(resolver, child.uri, originalName)
                        recoveredAny = true
                    } catch (_: Throwable) {
                    }
                }
            }
        }
        return if (recoveredAny) safQueryChildren(resolver, treeUri, parentDocId) else children
    }

    private fun safQuerySingleStamp(resolver: ContentResolver, docUri: Uri): Pair<Long, Long> {
        val projection = arrayOf(
            DocumentsContract.Document.COLUMN_SIZE,
            DocumentsContract.Document.COLUMN_LAST_MODIFIED,
        )
        resolver.query(docUri, projection, null, null, null)?.use { cursor ->
            if (cursor.moveToFirst()) {
                val sizeIdx = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_SIZE)
                val modIdx = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_LAST_MODIFIED)
                val size = if (sizeIdx >= 0 && !cursor.isNull(sizeIdx)) cursor.getLong(sizeIdx).coerceAtLeast(0L) else 0L
                val mod = if (modIdx >= 0 && !cursor.isNull(modIdx)) cursor.getLong(modIdx) else 0L
                return Pair(size, mod)
            }
        }
        return Pair(0L, 0L)
    }

    private fun safResolveTreeDisplayLabel(resolver: ContentResolver, treeUri: Uri): String {
        return try {
            val rootDocId = safTreeRootDocId(treeUri)
            val rootUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, rootDocId)
            val name = queryDisplayName(resolver, rootUri)?.trim()?.takeIf { it.isNotEmpty() }
            name ?: rootDocId.substringAfterLast(':').ifBlank { treeUri.toString() }
        } catch (_: Throwable) {
            treeUri.lastPathSegment ?: treeUri.toString()
        }
    }

    private fun safHasPersistedRwPermission(resolver: ContentResolver, treeUri: Uri): Boolean {
        val target = treeUri.toString()
        return resolver.persistedUriPermissions.any { perm ->
            perm.uri.toString() == target && perm.isReadPermission && perm.isWritePermission
        }
    }

    fun safVerifyTreeAccess(treeUriStr: String): String {
        return try {
            val treeUri = Uri.parse(treeUriStr)
            val resolver = applicationContext.contentResolver
            if (!safHasPersistedRwPermission(resolver, treeUri)) {
                return "Folder permission was revoked or is no longer writable."
            }
            val rootDocId = safTreeRootDocId(treeUri)
            val rootUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, rootDocId)
            val projection = arrayOf(
                DocumentsContract.Document.COLUMN_MIME_TYPE,
                DocumentsContract.Document.COLUMN_FLAGS,
            )
            var ok = false
            resolver.query(rootUri, projection, null, null, null)?.use { cursor ->
                if (cursor.moveToFirst()) {
                    val mimeIdx = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_MIME_TYPE)
                    val flagsIdx = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_FLAGS)
                    val mime = if (mimeIdx >= 0) cursor.getString(mimeIdx) else null
                    val flags = if (flagsIdx >= 0) cursor.getInt(flagsIdx) else 0
                    val isDir = mime == DocumentsContract.Document.MIME_TYPE_DIR
                    val supportsCreate = (flags and DocumentsContract.Document.FLAG_DIR_SUPPORTS_CREATE) != 0
                    ok = isDir && supportsCreate
                }
            }
            if (ok) "" else "Selected folder does not grant write access."
        } catch (t: Throwable) {
            t.message ?: "Could not verify Android folder access."
        }
    }

    fun safAvailableBytes(treeUriStr: String): Long {
        return try {
            val treeUri = Uri.parse(treeUriStr)
            val resolver = applicationContext.contentResolver
            val rootDocId = safTreeRootDocId(treeUri)
            val rootUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, rootDocId)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                resolver.openFileDescriptor(rootUri, "r")?.use { pfd ->
                    val stat = android.system.Os.fstatvfs(pfd.fileDescriptor)
                    return stat.f_bavail * stat.f_frsize
                }
            }
            -1L
        } catch (_: Throwable) {
            -1L
        }
    }

    fun safListEntries(treeUriStr: String, subdir: String): String {
        return try {
            val treeUri = Uri.parse(treeUriStr)
            val resolver = applicationContext.contentResolver
            safEnsureTreeObserved(treeUri)
            val children = synchronized(safTreeLock) {
                val parentDocId = safResolveSubdirDocId(resolver, treeUri, subdir, createIfMissing = false)
                    ?: return ""
                safRecoverOrphanedBackups(resolver, treeUri, parentDocId)
            }
            val sb = StringBuilder()
            for (child in children) {
                if (!child.isDir &&
                    (child.name.contains(SAF_TEMP_SUFFIX) || child.name.contains(SAF_BACKUP_SUFFIX))
                ) {
                    continue
                }
                // Column order must match `papercraft_tablet::android_motion::parse_saf_entries_tsv`:
                // `<is_dir>\t<size>\t<modified_ms>\t<name>`
                val cleanName = child.name.replace('\t', ' ').replace('\n', ' ').replace('\r', ' ')
                sb.append(if (child.isDir) '1' else '0')
                    .append('\t')
                    .append(child.size)
                    .append('\t')
                    .append(child.lastModified)
                    .append('\t')
                    .append(cleanName)
                    .append('\n')
            }
            sb.toString()
        } catch (t: Throwable) {
            "ERR:${t.message ?: "Failed listing SAF folder"}"
        }
    }

    fun safReadFileToStage(
        treeUriStr: String,
        subdir: String,
        name: String,
        dstStagePath: String,
    ): String {
        return try {
            val treeUri = Uri.parse(treeUriStr)
            val resolver = applicationContext.contentResolver
            val inputStream = synchronized(safTreeLock) {
                val parentDocId = safResolveSubdirDocId(resolver, treeUri, subdir, createIfMissing = false)
                    ?: return "NOT_FOUND"
                val children = safRecoverOrphanedBackups(resolver, treeUri, parentDocId)
                val target = children.firstOrNull { !it.isDir && it.name == name }
                    ?: return "NOT_FOUND"
                resolver.openInputStream(target.uri)
            } ?: return "ERR:Could not open SAF input stream"
            val dstFile = File(dstStagePath)
            dstFile.parentFile?.mkdirs()
            inputStream.use { input ->
                FileOutputStream(dstFile).use { out ->
                    val buf = ByteArray(64 * 1024)
                    while (true) {
                        val n = input.read(buf)
                        if (n <= 0) break
                        out.write(buf, 0, n)
                    }
                    out.flush()
                }
            }
            "OK"
        } catch (t: Throwable) {
            deleteFileQuietly(dstStagePath)
            "ERR:${t.message ?: "Failed reading SAF file"}"
        }
    }

    private fun safMimeForName(name: String): String {
        return when {
            name.endsWith(".json", ignoreCase = true) -> "application/json"
            else -> "application/octet-stream"
        }
    }

    fun safWriteStagedFileAtomic(
        treeUriStr: String,
        subdir: String,
        name: String,
        stagedSrcPath: String,
    ): String {
        val srcFile = File(stagedSrcPath)
        if (!srcFile.isFile) {
            return "ERR:Staged source file does not exist"
        }
        val expectedBytes = srcFile.length()
        val treeUri = Uri.parse(treeUriStr)
        val resolver = applicationContext.contentResolver
        var tempUri: Uri? = null
        var backupUri: Uri? = null
        return try {
            val parentDocId = synchronized(safTreeLock) {
                safResolveSubdirDocId(resolver, treeUri, subdir, createIfMissing = true)
            } ?: return "ERR:Could not open or create target SAF directory"
            val parentUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, parentDocId)
            val tempName = "$name.tmp.${stageSeq.incrementAndGet()}$SAF_TEMP_SUFFIX"
            val createdTemp = DocumentsContract.createDocument(
                resolver,
                parentUri,
                safMimeForName(name),
                tempName,
            ) ?: return "ERR:Could not create temporary SAF document"
            tempUri = createdTemp

            var written = 0L
            FileInputStream(srcFile).use { input ->
                openOutputStreamTruncating(resolver, createdTemp)?.use { output ->
                    val buf = ByteArray(64 * 1024)
                    while (true) {
                        val n = input.read(buf)
                        if (n <= 0) break
                        output.write(buf, 0, n)
                        written += n.toLong()
                    }
                    output.flush()
                    if (output is FileOutputStream) {
                        try {
                            output.fd.sync()
                        } catch (_: Throwable) {
                        }
                    }
                } ?: throw IOException("SAF output stream unavailable")
            }
            if (written != expectedBytes) {
                throw IOException("Incomplete SAF write ($written of $expectedBytes bytes)")
            }

            // Safe SAF swap under safTreeLock so concurrent listings cannot treat an active
            // `.pcraft_saf_bak` sibling as an orphaned backup and race the rename.
            val (reportedLen, finalMod) = synchronized(safTreeLock) {
                try {
                    val existingChildren = safQueryChildren(resolver, treeUri, parentDocId)
                    val backupName = "$name$SAF_BACKUP_SUFFIX"
                    existingChildren
                        .firstOrNull { !it.isDir && it.name == backupName }
                        ?.let { staleBak -> deleteEmptyDocumentQuietly(resolver, staleBak.uri) }

                    val existingTarget = existingChildren.firstOrNull { !it.isDir && it.name == name }
                    if (existingTarget != null) {
                        backupUri = DocumentsContract.renameDocument(resolver, existingTarget.uri, backupName)
                            ?: throw IOException("Could not move existing SAF document aside before overwrite")
                    }

                    val finalUri = DocumentsContract.renameDocument(resolver, createdTemp, name)
                        ?: throw IOException("Could not rename staged SAF document to $name")
                    tempUri = finalUri

                    val actualName = queryDisplayName(resolver, finalUri)
                    if (actualName != null && actualName != name) {
                        throw IOException("SAF provider renamed document unexpectedly to $actualName")
                    }

                    // Commit succeeded; remove backup sibling quietly.
                    backupUri?.let { bak ->
                        deleteEmptyDocumentQuietly(resolver, bak)
                        backupUri = null
                    }
                    val (finalLen, mod) = safQuerySingleStamp(resolver, finalUri)
                    val lenOut = if (finalLen > 0L) finalLen else expectedBytes
                    Pair(lenOut, mod)
                } catch (swapErr: Throwable) {
                    tempUri?.let { deleteEmptyDocumentQuietly(resolver, it) }
                    tempUri = null
                    backupUri?.let { bak ->
                        try {
                            DocumentsContract.renameDocument(resolver, bak, name)
                        } catch (_: Throwable) {
                        }
                    }
                    backupUri = null
                    throw swapErr
                }
            }
            "OK:$reportedLen\t$finalMod"
        } catch (t: Throwable) {
            tempUri?.let { deleteEmptyDocumentQuietly(resolver, it) }
            backupUri?.let { bak ->
                try {
                    DocumentsContract.renameDocument(resolver, bak, name)
                } catch (_: Throwable) {
                }
            }
            "ERR:${t.message ?: "Failed writing SAF file"}"
        }
    }

    fun safDeleteFile(treeUriStr: String, subdir: String, name: String): String {
        return try {
            val treeUri = Uri.parse(treeUriStr)
            val resolver = applicationContext.contentResolver
            synchronized(safTreeLock) {
                val parentDocId = safResolveSubdirDocId(resolver, treeUri, subdir, createIfMissing = false)
                    ?: return "NOT_FOUND"
                val children = safQueryChildren(resolver, treeUri, parentDocId)
                val target = children.firstOrNull { !it.isDir && it.name == name }
                    ?: return "NOT_FOUND"
                if (DocumentsContract.deleteDocument(resolver, target.uri)) "OK" else "ERR:Delete rejected"
            }
        } catch (t: Throwable) {
            "ERR:${t.message ?: "Failed deleting SAF file"}"
        }
    }

    fun safRenameFile(
        treeUriStr: String,
        srcSubdir: String,
        srcName: String,
        dstSubdir: String,
        dstName: String,
    ): String {
        return try {
            val treeUri = Uri.parse(treeUriStr)
            val resolver = applicationContext.contentResolver

            if (srcSubdir.trim().trim('/') == dstSubdir.trim().trim('/')) {
                if (srcName == dstName) return "OK"
                return synchronized(safTreeLock) {
                    val srcParentId = safResolveSubdirDocId(resolver, treeUri, srcSubdir, createIfMissing = false)
                        ?: return "ERR:Source SAF directory not found"
                    val siblings = safQueryChildren(resolver, treeUri, srcParentId)
                    val srcTarget = siblings.firstOrNull { !it.isDir && it.name == srcName }
                        ?: return "ERR:Source SAF file not found"
                    val backupName = "$dstName$SAF_BACKUP_SUFFIX"
                    siblings
                        .firstOrNull { !it.isDir && it.name == backupName }
                        ?.let { staleBak -> deleteEmptyDocumentQuietly(resolver, staleBak.uri) }
                    val existingDst = siblings.firstOrNull { !it.isDir && it.name == dstName }
                    var backupUri: Uri? = null
                    if (existingDst != null) {
                        backupUri = DocumentsContract.renameDocument(resolver, existingDst.uri, backupName)
                            ?: return "ERR:Could not move existing SAF file aside before rename"
                    }
                    val renamed = DocumentsContract.renameDocument(resolver, srcTarget.uri, dstName)
                    if (renamed == null) {
                        backupUri?.let { bak ->
                            try {
                                DocumentsContract.renameDocument(resolver, bak, dstName)
                            } catch (_: Throwable) {
                            }
                        }
                        return "ERR:Could not rename SAF file"
                    }
                    val actualName = queryDisplayName(resolver, renamed)
                    if (actualName != null && actualName != dstName) {
                        try {
                            DocumentsContract.renameDocument(resolver, renamed, srcName)
                        } catch (_: Throwable) {
                        }
                        backupUri?.let { bak ->
                            try {
                                DocumentsContract.renameDocument(resolver, bak, dstName)
                            } catch (_: Throwable) {
                            }
                        }
                        return "ERR:SAF provider renamed file unexpectedly to $actualName"
                    }
                    backupUri?.let { bak -> deleteEmptyDocumentQuietly(resolver, bak) }
                    "OK"
                }
            }

            // Cross-subdirectory move (e.g. root <-> trash): copy via private stage atomically, then delete source.
            val srcUri = synchronized(safTreeLock) {
                val srcParentId = safResolveSubdirDocId(resolver, treeUri, srcSubdir, createIfMissing = false)
                    ?: return "ERR:Source SAF directory not found"
                safQueryChildren(resolver, treeUri, srcParentId)
                    .firstOrNull { !it.isDir && it.name == srcName }
                    ?.uri
                    ?: return "ERR:Source SAF file not found"
            }
            val stageTmp = File(
                pendingImportsDir(),
                "saf_move_${stageSeq.incrementAndGet()}_${System.nanoTime()}.bin",
            )
            try {
                val readRes = safReadFileToStage(treeUriStr, srcSubdir, srcName, stageTmp.absolutePath)
                if (readRes != "OK") {
                    return "ERR:Failed staging SAF file for move ($readRes)"
                }
                val writeRes = safWriteStagedFileAtomic(treeUriStr, dstSubdir, dstName, stageTmp.absolutePath)
                if (!writeRes.startsWith("OK:")) {
                    return writeRes
                }
                synchronized(safTreeLock) {
                    deleteEmptyDocumentQuietly(resolver, srcUri)
                }
                "OK"
            } finally {
                deleteFileQuietly(stageTmp.absolutePath)
            }
        } catch (t: Throwable) {
            "ERR:${t.message ?: "Failed moving SAF file"}"
        }
    }

    fun safReleaseTreePermission(treeUriStr: String) {
        try {
            val uri = Uri.parse(treeUriStr)
            applicationContext.contentResolver.releasePersistableUriPermission(
                uri,
                Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION,
            )
        } catch (_: Throwable) {
        }
    }

    private fun encodePendingSaveQueue(): JSONArray {
        val arr = JSONArray()
        for (item in pendingSaveQueue) {
            arr.put(item.toJson())
        }
        return arr
    }

    private fun decodePendingSaveJson(raw: String?): PendingSaveRequest? {
        if (raw.isNullOrBlank()) return null
        return try {
            PendingSaveRequest.fromJson(JSONObject(raw))
        } catch (_: Throwable) {
            null
        }
    }

    private fun decodePendingSaveQueueJson(raw: String?): List<PendingSaveRequest> {
        if (raw.isNullOrBlank()) return emptyList()
        return try {
            val arr = JSONArray(raw)
            val out = ArrayList<PendingSaveRequest>(arr.length())
            for (i in 0 until arr.length()) {
                PendingSaveRequest.fromJson(arr.optJSONObject(i))?.let { out.add(it) }
            }
            out
        } catch (_: Throwable) {
            emptyList()
        }
    }

    private fun persistPendingSaveState(syncCommit: Boolean) {
        try {
            val prefs = getSharedPreferences(PREFS_PENDING_EXPORTS, Context.MODE_PRIVATE)
            val editor = prefs.edit()
            val active = activeSaveRequest
            if (active != null) {
                editor.putString(KEY_ACTIVE_SAVE_JSON, active.toJson().toString())
            } else {
                editor.remove(KEY_ACTIVE_SAVE_JSON)
            }
            if (pendingSaveQueue.isNotEmpty()) {
                editor.putString(KEY_PENDING_SAVE_QUEUE_JSON, encodePendingSaveQueue().toString())
            } else {
                editor.remove(KEY_PENDING_SAVE_QUEUE_JSON)
            }
            if (syncCommit) {
                editor.commit()
            } else {
                editor.apply()
            }
        } catch (_: Throwable) {
        }
    }

    private fun restorePendingSaveState(savedInstanceState: Bundle?) {
        val prefs = try {
            getSharedPreferences(PREFS_PENDING_EXPORTS, Context.MODE_PRIVATE)
        } catch (_: Throwable) {
            null
        }
        if (savedInstanceState != null) {
            val activeRaw = savedInstanceState.getString(KEY_ACTIVE_SAVE_JSON)
                ?: prefs?.getString(KEY_ACTIVE_SAVE_JSON, null)
            activeSaveRequest = decodePendingSaveJson(activeRaw)
            val queueRaw = savedInstanceState.getString(KEY_PENDING_SAVE_QUEUE_JSON)
                ?: prefs?.getString(KEY_PENDING_SAVE_QUEUE_JSON, null)
            pendingSaveQueue.clear()
            for (req in decodePendingSaveQueueJson(queueRaw)) {
                pendingSaveQueue.addLast(req)
            }
        } else {
            activeSaveRequest = null
            pendingSaveQueue.clear()
        }
    }

    private fun pendingExportsDir(): File = File(filesDir, PENDING_EXPORTS_DIR)

    private fun pendingImportsDir(): File = File(filesDir, PENDING_IMPORTS_DIR)

    private fun referencedStagedExportPathsFromPrefs(): MutableSet<String> {
        val keep = HashSet<String>()
        try {
            val prefs = getSharedPreferences(PREFS_PENDING_EXPORTS, Context.MODE_PRIVATE)
            decodePendingSaveJson(prefs.getString(KEY_ACTIVE_SAVE_JSON, null))
                ?.let { keep.add(it.stagedPath) }
            for (req in decodePendingSaveQueueJson(prefs.getString(KEY_PENDING_SAVE_QUEUE_JSON, null))) {
                keep.add(req.stagedPath)
            }
        } catch (_: Throwable) {
        }
        return keep
    }

    private fun sweepStalePendingExports() {
        val appCtx = applicationContext
        val cacheRoot = appCtx.cacheDir
        val exportsRoot = File(appCtx.filesDir, PENDING_EXPORTS_DIR)
        val importsRoot = File(appCtx.filesDir, PENDING_IMPORTS_DIR)
        val referenced = referencedStagedExportPathsFromPrefs()
        activeSaveRequest?.let { referenced.add(it.stagedPath) }
        for (req in pendingSaveQueue) {
            referenced.add(req.stagedPath)
        }
        try {
            fileIoExecutor.execute {
                val now = System.currentTimeMillis()
                cacheRoot.listFiles()?.forEach { f ->
                    if (f.isFile && f.name.startsWith(PENDING_EXPORT_PREFIX) && f.name.endsWith(".bin")) {
                        deleteFileQuietly(f.absolutePath)
                    }
                }
                exportsRoot.listFiles()?.forEach { f ->
                    if (!f.isFile) return@forEach
                    val path = f.absolutePath
                    if (inFlightWritePaths.contains(path)) return@forEach
                    val ageMs = now - f.lastModified()
                    if (!referenced.contains(path) || ageMs > STALE_STAGE_MAX_AGE_MS) {
                        deleteFileQuietly(path)
                    }
                }
                importsRoot.listFiles()?.forEach { f ->
                    if (f.isFile && (now - f.lastModified()) > STALE_STAGE_MAX_AGE_MS) {
                        deleteFileQuietly(f.absolutePath)
                    }
                }
            }
        } catch (_: Throwable) {
        }
    }

    private fun deleteStagedExportQuietly(path: String?) {
        if (path.isNullOrBlank()) return
        try {
            fileIoExecutor.execute {
                deleteFileQuietly(path)
            }
        } catch (_: Throwable) {
            deleteFileQuietly(path)
        }
    }

    private fun enqueuePendingSave(req: PendingSaveRequest) {
        runOnUiThread {
            if (activityDestroyed) {
                deleteStagedExportQuietly(req.stagedPath)
                return@runOnUiThread
            }
            pendingSaveQueue.addLast(req)
            persistPendingSaveState(syncCommit = false)
            launchNextPendingSaveIfIdle()
        }
    }

    private fun launchNextPendingSaveIfIdle() {
        if (activityDestroyed || activeSaveRequest != null) return
        val next = pendingSaveQueue.removeFirstOrNull() ?: return
        val stagedFile = File(next.stagedPath)
        if (!stagedFile.isFile || stagedFile.length() <= 0L) {
            deleteStagedExportQuietly(next.stagedPath)
            persistPendingSaveState(syncCommit = false)
            postFileResult(false, "Error: Export file was empty or missing before saving.")
            launchNextPendingSaveIfIdle()
            return
        }
        activeSaveRequest = next
        persistPendingSaveState(syncCommit = true)
        try {
            createDocLauncher.launch(CreateDocumentRequest(next.mimeType, next.suggestedName))
        } catch (t: Throwable) {
            if (activeSaveRequest?.stagedPath == next.stagedPath) {
                activeSaveRequest = null
                persistPendingSaveState(syncCommit = false)
            }
            deleteStagedExportQuietly(next.stagedPath)
            postFileResult(false, "Error: Failed to start export (${t.message ?: "unknown"})")
            launchNextPendingSaveIfIdle()
        }
    }

    fun saveStagedDocument(mimeType: String, suggestedName: String, stagedPath: String) {
        val safeMime = mimeType.trim().takeIf { it.isNotEmpty() && it != "*/*" }
            ?: "application/octet-stream"
        val nameHint = suggestedName.ifBlank { "Quick_Notes" }
        if (stagedPath.isBlank()) {
            postFileResult(false, "Error: Missing staged export path.")
            return
        }
        try {
            fileIoExecutor.execute {
                val stagedFile = File(stagedPath)
                if (!stagedFile.isFile || stagedFile.length() <= 0L) {
                    deleteFileQuietly(stagedPath)
                    postFileResult(false, "Error: Export produced empty data (0 bytes).")
                    return@execute
                }
                enqueuePendingSave(PendingSaveRequest(safeMime, nameHint, stagedPath))
            }
        } catch (t: Throwable) {
            deleteStagedExportQuietly(stagedPath)
            postFileResult(false, "Error: Failed to start export (${t.message ?: "executor error"})")
        }
    }

    fun saveDocumentBytes(mimeType: String, suggestedName: String, bytes: ByteArray) {
        if (bytes.isEmpty()) {
            postFileResult(false, "Error: Export produced empty data (0 bytes).")
            return
        }
        val safeMime = mimeType.trim().takeIf { it.isNotEmpty() && it != "*/*" }
            ?: "application/octet-stream"
        val nameHint = suggestedName.ifBlank { "Quick_Notes" }
        val exportsDir = pendingExportsDir()
        try {
            fileIoExecutor.execute {
                var tmpFile: File? = null
                var finalFile: File? = null
                try {
                    if (!exportsDir.exists() && !exportsDir.mkdirs()) {
                        throw IOException("Could not create export staging directory")
                    }
                    val stem = "${PENDING_EXPORT_PREFIX}${stageSeq.incrementAndGet()}_${System.nanoTime()}"
                    val tmp = File(exportsDir, "$stem.tmp")
                    val target = File(exportsDir, "$stem.bin")
                    tmpFile = tmp
                    FileOutputStream(tmp).use { out ->
                        out.write(bytes)
                        out.flush()
                        try {
                            out.fd.sync()
                        } catch (_: Throwable) {
                        }
                    }
                    if (!tmp.renameTo(target)) {
                        throw IOException("Could not finalize staged export file")
                    }
                    finalFile = target
                    if (target.length() != bytes.size.toLong() || target.length() <= 0L) {
                        throw IOException("Staged export file size mismatch")
                    }
                    enqueuePendingSave(PendingSaveRequest(safeMime, nameHint, target.absolutePath))
                } catch (t: Throwable) {
                    deleteFileQuietly(tmpFile?.absolutePath)
                    deleteFileQuietly(finalFile?.absolutePath)
                    postFileResult(false, "Error: Failed to stage export (${t.message ?: "I/O error"})")
                }
            }
        } catch (t: Throwable) {
            postFileResult(false, "Error: Failed to start export (${t.message ?: "executor error"})")
        }
    }

    fun printPdfBytes(
        jobName: String,
        pdfBytes: ByteArray,
        pageCount: Int,
        defaultLandscape: Boolean,
    ) {
        val safeName = jobName.ifBlank { "PaperCraft Notebook" }
        val safePages = pageCount.coerceAtLeast(1)
        runOnUiThread {
            try {
                val printManager = getSystemService(Context.PRINT_SERVICE) as? PrintManager
                if (printManager == null) {
                    if (rustBridgeReady) {
                        safeNativeCall {
                            nativeOnFileResult(false, "Error: Android Print Service is unavailable on this device.")
                        }
                    }
                    return@runOnUiThread
                }
                val attrs = PrintAttributes.Builder()
                    .setMediaSize(
                        if (defaultLandscape) {
                            PrintAttributes.MediaSize.UNKNOWN_LANDSCAPE
                        } else {
                            PrintAttributes.MediaSize.UNKNOWN_PORTRAIT
                        },
                    )
                    .build()
                printManager.print(
                    safeName,
                    PdfBytesPrintDocumentAdapter(safeName, pdfBytes, safePages),
                    attrs,
                )
            } catch (t: Throwable) {
                if (rustBridgeReady) {
                    safeNativeCall {
                        nativeOnFileResult(
                            false,
                            "Error: Failed to start print (${t.message ?: "unknown"})",
                        )
                    }
                }
            }
        }
    }

    fun openExternalUrl(url: String) {
        runOnUiThread {
            try {
                val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url)).apply {
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                }
                startActivity(intent)
            } catch (_: Throwable) {
            }
        }
    }

    fun readClipboardText(): String? {
        return try {
            val cm = getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager ?: return null
            val clip = cm.primaryClip ?: return null
            if (clip.itemCount <= 0) return null
            clip.getItemAt(0).coerceToText(this)?.toString()
        } catch (_: Throwable) {
            null
        }
    }

    fun writeClipboardText(text: String) {
        runOnUiThread {
            try {
                val cm = getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager ?: return@runOnUiThread
                cm.setPrimaryClip(ClipData.newPlainText("PaperCraft", text))
            } catch (_: Throwable) {
            }
        }
    }

    override fun stateChanged(newState: State?, dismissed: Boolean) {
        if (newState != null) {
            super.stateChanged(newState, dismissed)
        }
        if (!suppressTextInputCallback && rustBridgeReady && newState != null) {
            val elapsedMs = SystemClock.uptimeMillis() - activeImeSessionStartedUptimeMs
            val allowDismissed = dismissed && (
                (imeVisibleInActiveSession && (!lastRawImeVisible || elapsedMs >= 350L)) ||
                    elapsedMs >= 450L
                )
            safeNativeCall {
                nativeOnTextInputState(
                    activeImeSessionGen,
                    newState.text ?: "",
                    newState.selectionStart,
                    newState.selectionEnd,
                    allowDismissed,
                )
            }
        }
    }

    override fun onEditorAction(action: Int) {
        super.onEditorAction(action)
        if (!suppressTextInputCallback && rustBridgeReady) {
            safeNativeCall {
                nativeOnEditorAction(activeImeSessionGen, action)
            }
        }
    }

    fun syncTextInputSession(
        sessionGen: Long,
        text: String,
        selectionStartUtf16: Int,
        selectionEndUtf16: Int,
        flags: Int,
    ) {
        val isPassword = (flags and IME_SESSION_FLAG_PASSWORD) != 0
        val isMultiline = (flags and IME_SESSION_FLAG_MULTILINE) != 0
        runOnUiThread {
            activeImeSessionGen = sessionGen
            activeImeSessionStartedUptimeMs = SystemClock.uptimeMillis()
            imeVisibleInActiveSession = lastRawImeVisible
            val inputType = when {
                isPassword -> InputType.TYPE_CLASS_TEXT or
                    InputType.TYPE_TEXT_VARIATION_PASSWORD or
                    InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
                isMultiline -> InputType.TYPE_CLASS_TEXT or
                    InputType.TYPE_TEXT_FLAG_MULTI_LINE or
                    InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
                else -> InputType.TYPE_CLASS_TEXT
            }
            val actionId = if (isMultiline) {
                EditorInfo.IME_ACTION_NONE
            } else {
                EditorInfo.IME_ACTION_DONE
            }
            val imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN or
                EditorInfo.IME_FLAG_NO_EXTRACT_UI or
                (if (isMultiline) EditorInfo.IME_FLAG_NO_ENTER_ACTION else 0)
            val len = text.length
            val clampedStart = selectionStartUtf16.coerceIn(0, len)
            val clampedEnd = selectionEndUtf16.coerceIn(0, len)
            val wasInitialized = imeEditorInfoInitialized
            val editorInfoChanged = !imeEditorInfoInitialized ||
                inputType != lastImeInputType ||
                actionId != lastImeActionId ||
                imeOptions != lastImeOptions
            suppressTextInputCallback = true
            try {
                if (editorInfoChanged) {
                    setImeEditorInfoFields(inputType, actionId, imeOptions)
                    imeEditorInfoInitialized = true
                    lastImeInputType = inputType
                    lastImeActionId = actionId
                    lastImeOptions = imeOptions
                }
                setTextInputState(State(text, clampedStart, clampedEnd, -1, -1))
                if (wasInitialized && editorInfoChanged && lastRawImeVisible) {
                    val imm = getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
                    currentFocus?.let { imm?.restartInput(it) }
                }
            } catch (_: Throwable) {
            } finally {
                suppressTextInputCallback = false
            }
        }
    }

    private fun openOutputStreamTruncating(resolver: ContentResolver, uri: Uri): OutputStream? {
        return try {
            resolver.openOutputStream(uri, "wt")
        } catch (_: Throwable) {
            try {
                resolver.openOutputStream(uri, "w")
            } catch (_: Throwable) {
                resolver.openOutputStream(uri)
            }
        }
    }

    private fun deleteEmptyDocumentQuietly(resolver: ContentResolver, uri: Uri) {
        try {
            DocumentsContract.deleteDocument(resolver, uri)
        } catch (_: Throwable) {
            try {
                resolver.delete(uri, null, null)
            } catch (_: Throwable) {
            }
        }
    }

    private fun handleCreateDocumentResult(uri: Uri?) {
        val prefsFallback = if (activeSaveRequest == null) {
            try {
                val prefs = getSharedPreferences(PREFS_PENDING_EXPORTS, Context.MODE_PRIVATE)
                decodePendingSaveJson(prefs.getString(KEY_ACTIVE_SAVE_JSON, null))
            } catch (_: Throwable) {
                null
            }
        } else {
            null
        }
        val req = activeSaveRequest ?: prefsFallback
        activeSaveRequest = null

        if (uri == null) {
            deleteStagedExportQuietly(req?.stagedPath)
            while (pendingSaveQueue.isNotEmpty()) {
                pendingSaveQueue.removeFirstOrNull()?.let { deleteStagedExportQuietly(it.stagedPath) }
            }
            persistPendingSaveState(syncCommit = false)
            postFileResult(true, "")
            return
        }

        val appCtx = applicationContext
        val resolver = appCtx.contentResolver
        if (req == null) {
            persistPendingSaveState(syncCommit = false)
            fileIoExecutor.execute {
                deleteEmptyDocumentQuietly(resolver, uri)
            }
            postFileResult(
                false,
                "Error: Export data was no longer available to save. Please try exporting again.",
            )
            return
        }

        persistPendingSaveState(syncCommit = false)
        val stagedPath = req.stagedPath
        inFlightWritePaths.add(stagedPath)
        try {
            fileIoExecutor.execute {
                val stagedFile = File(stagedPath)
                var totalWritten = 0L
                try {
                    if (!stagedFile.isFile) {
                        throw IOException("Staged export file is missing")
                    }
                    val expectedBytes = stagedFile.length()
                    if (expectedBytes <= 0L) {
                        throw IOException("Staged export file is empty (0 bytes)")
                    }
                    FileInputStream(stagedFile).use { input ->
                        openOutputStreamTruncating(resolver, uri)?.use { output ->
                            val buffer = ByteArray(64 * 1024)
                            while (true) {
                                val read = input.read(buffer)
                                if (read <= 0) break
                                output.write(buffer, 0, read)
                                totalWritten += read.toLong()
                            }
                            output.flush()
                            if (output is FileOutputStream) {
                                try {
                                    output.fd.sync()
                                } catch (_: Throwable) {
                                }
                            }
                        } ?: throw IOException("Output stream unavailable")
                    }
                    if (totalWritten != expectedBytes || totalWritten <= 0L) {
                        throw IOException("Incomplete write ($totalWritten of $expectedBytes bytes)")
                    }
                    val name = queryDisplayName(resolver, uri) ?: req.suggestedName
                    postFileResult(false, "Saved $name (${formatByteCount(totalWritten)}).")
                } catch (t: Throwable) {
                    if (totalWritten == 0L) {
                        deleteEmptyDocumentQuietly(resolver, uri)
                    }
                    postFileResult(false, "Error: Could not write file (${t.message ?: "I/O error"})")
                } finally {
                    inFlightWritePaths.remove(stagedPath)
                    deleteFileQuietly(stagedPath)
                }
            }
        } catch (t: Throwable) {
            inFlightWritePaths.remove(stagedPath)
            deleteFileQuietly(stagedPath)
            deleteEmptyDocumentQuietly(resolver, uri)
            postFileResult(false, "Error: Could not write file (${t.message ?: "executor error"})")
        }
        if (!activityDestroyed) {
            launchNextPendingSaveIfIdle()
        }
    }

    private fun registerActivityResultLaunchers() {
        openDocLauncher = registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
            if (uri == null) {
                postFileResult(true, "")
                return@registerForActivityResult
            }
            handlePickedUri(uri)
        }

        openMultipleDocsLauncher =
            registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
                if (uris.isNullOrEmpty()) {
                    postFileResult(true, "")
                    return@registerForActivityResult
                }
                if (uris.size == 1) {
                    handlePickedUri(uris[0])
                    return@registerForActivityResult
                }
                handlePickedUris(uris)
            }

        pickImageLauncher = registerForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
            if (uri == null) {
                postFileResult(true, "")
                return@registerForActivityResult
            }
            handlePickedUri(uri)
        }

        createDocLauncher =
            registerForActivityResult(CreateDocumentWithMimeContract()) { uri ->
                handleCreateDocumentResult(uri)
            }

        openFolderLauncher =
            registerForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
                if (uri == null) {
                    postFolderResult(true, "", "", "")
                    return@registerForActivityResult
                }
                try {
                    val flags = Intent.FLAG_GRANT_READ_URI_PERMISSION or
                        Intent.FLAG_GRANT_WRITE_URI_PERMISSION
                    contentResolver.takePersistableUriPermission(uri, flags)
                    val label = safResolveTreeDisplayLabel(contentResolver, uri)
                    postFolderResult(false, uri.toString(), label, "")
                } catch (t: Throwable) {
                    postFolderResult(
                        false,
                        "",
                        "",
                        "Could not persist Android folder permission (${t.message ?: "denied"}).",
                    )
                }
            }
    }

    private fun queueIncomingIntent(intent: Intent?) {
        val uri = extractIncomingUri(intent) ?: return
        if (rustBridgeReady) {
            dispatchExternalUri(uri)
        } else {
            pendingExternalUri = uri
        }
    }

    private fun extractIncomingUri(intent: Intent?): Uri? {
        if (intent == null) return null
        if ((intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0) return null
        val candidate = when (intent.action) {
            Intent.ACTION_VIEW ->
                intent.data ?: intent.clipData?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.uri
            Intent.ACTION_SEND -> {
                val streamUri = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
                } else {
                    @Suppress("DEPRECATION")
                    intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM)
                }
                streamUri
                    ?: intent.data
                    ?: intent.clipData?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.uri
            }
            else -> null
        } ?: return null
        val scheme = candidate.scheme?.lowercase() ?: return null
        return if (scheme == "content" || scheme == "file") candidate else null
    }

    private fun dispatchExternalUri(uri: Uri) {
        if (activityDestroyed) return
        try {
            fileIoExecutor.execute {
                readAndForwardUri(uri, emptySet(), isExternalOpen = true)
            }
        } catch (t: Throwable) {
            if (!activityDestroyed && rustBridgeReady) {
                safeNativeCall {
                    nativeOnFileResult(false, "Error: Could not open file (${t.message ?: "executor error"})")
                }
            }
        }
    }

    private fun handlePickedUri(uri: Uri) {
        val expectedExtensions = pendingDocumentExtensions
        pendingDocumentExtensions = emptySet()
        if (activityDestroyed) return
        try {
            fileIoExecutor.execute {
                readAndForwardUri(uri, expectedExtensions, isExternalOpen = false)
            }
        } catch (t: Throwable) {
            if (!activityDestroyed && rustBridgeReady) {
                safeNativeCall {
                    nativeOnFileResult(false, "Error: Could not open file (${t.message ?: "executor error"})")
                }
            }
        }
    }

    private fun handlePickedUris(uris: List<Uri>) {
        val expectedExtensions = pendingDocumentExtensions
        pendingDocumentExtensions = emptySet()
        if (activityDestroyed) return
        if (rustBridgeReady) {
            safeNativeCall { nativeOnFileBatchStarted(uris.size) }
        }
        try {
            fileIoExecutor.execute {
                try {
                    for (uri in uris) {
                        if (activityDestroyed) break
                        readAndForwardUri(uri, expectedExtensions, isExternalOpen = false)
                    }
                } finally {
                    if (!activityDestroyed && rustBridgeReady) {
                        safeNativeCall { nativeOnFileBatchFinished() }
                    }
                }
            }
        } catch (t: Throwable) {
            if (!activityDestroyed && rustBridgeReady) {
                safeNativeCall {
                    nativeOnFileResult(false, "Error: Could not open files (${t.message ?: "executor error"})")
                    nativeOnFileBatchFinished()
                }
            }
        }
    }

    private fun readAndForwardUri(
        uri: Uri,
        expectedExtensions: Set<String>,
        isExternalOpen: Boolean,
    ) {
        val appCtx = applicationContext
        val resolver = appCtx.contentResolver
        val importsDir = File(appCtx.filesDir, PENDING_IMPORTS_DIR)
        val name = resolveUriDisplayName(resolver, uri)
        if (expectedExtensions.isNotEmpty()) {
            val ext = name.substringAfterLast('.', "").lowercase()
            if (ext.isNotEmpty() && !expectedExtensions.contains(ext)) {
                postFileResult(false, "Error: Unsupported file extension .$ext.")
                return
            }
        }
        try {
            val stagedFile = stageUriToFileBounded(
                resolver = resolver,
                importsDir = importsDir,
                uri = uri,
                validateExternalHeader = isExternalOpen,
                displayName = name,
            )
            postStagedImport(name, stagedFile.absolutePath, isExternalOpen)
        } catch (t: UnsupportedExternalFileException) {
            postFileResult(false, "Error: ${t.message}")
        } catch (t: Throwable) {
            postFileResult(false, "Error: Could not read file (${t.message ?: "I/O error"})")
        }
    }

    private fun resolveUriDisplayName(resolver: ContentResolver, uri: Uri): String {
        val queried = queryDisplayName(resolver, uri)?.trim()?.takeIf { it.isNotEmpty() }
        if (queried != null) return queried
        val lastSeg = uri.lastPathSegment?.substringAfterLast('/')?.trim()?.takeIf { it.isNotEmpty() }
        return lastSeg ?: "document"
    }

    private fun queryDisplayName(resolver: ContentResolver, uri: Uri): String? {
        return try {
            resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                ?.use { cursor ->
                    if (cursor.moveToFirst()) {
                        val idx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                        if (idx >= 0) cursor.getString(idx) else null
                    } else {
                        null
                    }
                }
        } catch (_: Throwable) {
            null
        }
    }

    private fun isPackageMagicHeader(head: ByteArray, len: Int): Boolean {
        if (len < 4) return false
        val m0 = head[0].toInt() and 0xFF
        val m1 = head[1].toInt() and 0xFF
        val m2 = head[2].toInt() and 0xFF
        val m3 = head[3].toInt() and 0xFF
        return (m0 == 'P'.code || m0 == 'N'.code) &&
            m1 == 'C'.code &&
            m2 == 'P'.code &&
            m3 == 'K'.code
    }

    private fun isEncryptedSyncMagicHeader(head: ByteArray, len: Int): Boolean {
        if (len < 4) return false
        return (head[0].toInt() and 0xFF) == 'P'.code &&
            (head[1].toInt() and 0xFF) == 'C'.code &&
            (head[2].toInt() and 0xFF) == 'E'.code &&
            (head[3].toInt() and 0xFF) == '1'.code
    }

    private fun isEncryptedSyncDisplayName(displayName: String): Boolean {
        val lower = displayName.trim().lowercase(java.util.Locale.ROOT)
        return lower.endsWith(".pcraft.enc") ||
            lower.endsWith(".ncraft.enc") ||
            lower.endsWith(".json.enc")
    }

    private fun isPackageDisplayName(displayName: String): Boolean {
        val lower = displayName.trim().lowercase(java.util.Locale.ROOT)
        return lower.endsWith(".pcraftpkg") || lower.endsWith(".ncraftpkg")
    }

    private fun looksLikeSupportedExternalHeader(head: ByteArray, len: Int): Boolean {
        if (len <= 0) return false
        if (len >= 4) {
            val m0 = head[0].toInt() and 0xFF
            val m1 = head[1].toInt() and 0xFF
            val m2 = head[2].toInt() and 0xFF
            val m3 = head[3].toInt() and 0xFF
            val isMagic = (m0 == 'P'.code || m0 == 'N'.code) &&
                m1 == 'C'.code &&
                ((m2 == 'F'.code && m3 == 'T'.code) || (m2 == 'P'.code && m3 == 'K'.code))
            if (isMagic) return true
        }
        val pdfScanLimit = min(len, 1024)
        for (i in 0..(pdfScanLimit - 5)) {
            if (head[i] == '%'.code.toByte() &&
                head[i + 1] == 'P'.code.toByte() &&
                head[i + 2] == 'D'.code.toByte() &&
                head[i + 3] == 'F'.code.toByte() &&
                head[i + 4] == '-'.code.toByte()
            ) {
                return true
            }
        }
        var idx = 0
        if (len >= 3 &&
            (head[0].toInt() and 0xFF) == 0xEF &&
            (head[1].toInt() and 0xFF) == 0xBB &&
            (head[2].toInt() and 0xFF) == 0xBF
        ) {
            idx = 3
        }
        while (idx < len) {
            val b = head[idx].toInt() and 0xFF
            if (b == 0x20 || b == 0x09 || b == 0x0A || b == 0x0D) {
                idx++
            } else {
                return b == '{'.code
            }
        }
        return false
    }

    private fun stageUriToFileBounded(
        resolver: ContentResolver,
        importsDir: File,
        uri: Uri,
        validateExternalHeader: Boolean,
        displayName: String,
    ): File {
        if (!importsDir.exists() && !importsDir.mkdirs()) {
            throw IOException("Could not create import staging directory")
        }
        val stagedFile = File(importsDir, "pending_import_${stageSeq.incrementAndGet()}_${System.nanoTime()}.bin")
        val buf = ByteArray(16 * 1024)
        val headBuf = ByteArray(1024)
        var headLen = 0
        var total = 0L
        var headerChecked = !validateExternalHeader
        var maxBytes = if (isPackageDisplayName(displayName)) {
            MAX_PACKAGE_IMPORT_BYTES
        } else {
            MAX_READ_BYTES
        }
        var limitFinalized = isPackageDisplayName(displayName)
        try {
            resolver.openInputStream(uri)?.use { input ->
                FileOutputStream(stagedFile).use { out ->
                    while (true) {
                        val n = input.read(buf)
                        if (n <= 0) break
                        if (headLen < headBuf.size) {
                            val toCopy = min(n, headBuf.size - headLen)
                            System.arraycopy(buf, 0, headBuf, headLen, toCopy)
                            headLen += toCopy
                        }
                        if (!limitFinalized && headLen >= 4) {
                            if (isPackageMagicHeader(headBuf, headLen)) {
                                maxBytes = MAX_PACKAGE_IMPORT_BYTES
                            }
                            limitFinalized = true
                        }
                        total += n.toLong()
                        if (total > maxBytes) {
                            val limitMiB = maxBytes / (1024L * 1024L)
                            throw IOException("File exceeds $limitMiB MiB limit")
                        }
                        if (!headerChecked && headLen >= headBuf.size) {
                            if (isEncryptedSyncMagicHeader(headBuf, headLen) ||
                                isEncryptedSyncDisplayName(displayName)
                            ) {
                                throw UnsupportedExternalFileException.encryptedSynced()
                            }
                            if (!looksLikeSupportedExternalHeader(headBuf, headLen)) {
                                throw UnsupportedExternalFileException.unsupported(displayName)
                            }
                            headerChecked = true
                        }
                        out.write(buf, 0, n)
                    }
                    if (!headerChecked) {
                        if (isEncryptedSyncMagicHeader(headBuf, headLen) ||
                            isEncryptedSyncDisplayName(displayName)
                        ) {
                            throw UnsupportedExternalFileException.encryptedSynced()
                        }
                        if (!looksLikeSupportedExternalHeader(headBuf, headLen)) {
                            throw UnsupportedExternalFileException.unsupported(displayName)
                        }
                    }
                    if (total <= 0L) {
                        throw IOException("File is empty (0 bytes)")
                    }
                    out.flush()
                    try {
                        out.fd.sync()
                    } catch (_: Throwable) {
                    }
                }
            } ?: throw IOException("Input stream unavailable")
            if (stagedFile.length() != total || total <= 0L) {
                throw IOException("Incomplete staged import ($total bytes)")
            }
            return stagedFile
        } catch (t: Throwable) {
            deleteFileQuietly(stagedFile.absolutePath)
            throw t
        }
    }

    private fun isStylusToolType(toolType: Int): Boolean {
        return toolType == MotionEvent.TOOL_TYPE_STYLUS || toolType == MotionEvent.TOOL_TYPE_ERASER
    }

    private fun isStylusMotionSource(ev: MotionEvent): Boolean {
        if (ev.isFromSource(InputDevice.SOURCE_STYLUS) ||
            ev.isFromSource(InputDevice.SOURCE_BLUETOOTH_STYLUS)
        ) {
            return true
        }
        val dev = ev.device ?: return false
        if (dev.isVirtual || dev.id < 0) {
            return false
        }
        val devSources = dev.sources
        return (devSources and InputDevice.SOURCE_STYLUS) == InputDevice.SOURCE_STYLUS ||
            (devSources and InputDevice.SOURCE_BLUETOOTH_STYLUS) == InputDevice.SOURCE_BLUETOOTH_STYLUS ||
            hasStylusButtonKeys(dev) ||
            isStrongStylusDeviceName(dev.name)
    }

    private fun normalizeStylusToolType(
        ev: MotionEvent,
        rawToolType: Int,
        actionMasked: Int,
        buttonState: Int,
        actionButton: Int,
    ): Int {
        if (rawToolType == MotionEvent.TOOL_TYPE_STYLUS ||
            rawToolType == MotionEvent.TOOL_TYPE_ERASER ||
            rawToolType == MotionEvent.TOOL_TYPE_FINGER ||
            rawToolType == TOOL_TYPE_PALM
        ) {
            return rawToolType
        }
        val hasExplicitStylusButton =
            ((buttonState or actionButton) and EXPLICIT_STYLUS_BUTTON_MASK) != 0
        val isButtonAction = actionMasked == MotionEvent.ACTION_BUTTON_PRESS ||
            actionMasked == MotionEvent.ACTION_BUTTON_RELEASE
        if (hasExplicitStylusButton ||
            (rawToolType == MotionEvent.TOOL_TYPE_UNKNOWN && isStylusMotionSource(ev)) ||
            (isButtonAction && isStylusMotionSource(ev))
        ) {
            return MotionEvent.TOOL_TYPE_STYLUS
        }
        return rawToolType
    }

    private fun isStylusScanCode(scanCode: Int): Boolean {
        return scanCode == SCAN_BTN_STYLUS ||
            scanCode == SCAN_BTN_STYLUS2 ||
            scanCode == SCAN_BTN_STYLUS3 ||
            scanCode == SCAN_BTN_TOOL_RUBBER ||
            scanCode == SCAN_OEM_STYLUS_DOUBLE_TAP
    }

    private fun isLinuxDigiNonButtonToolScanCode(scanCode: Int): Boolean {
        return scanCode in SCAN_LINUX_DIGI_TOOL_MIN..SCAN_LINUX_DIGI_TOOL_MAX &&
            !isStylusScanCode(scanCode)
    }

    private fun isStrongStylusDeviceName(name: String): Boolean {
        val lower = name.lowercase(java.util.Locale.ROOT)
        return lower.contains("stylus") ||
            lower.contains("pencil") ||
            lower.contains("ts_pen") ||
            lower.contains("spen") ||
            lower.contains("s-pen") ||
            lower.contains("mpen") ||
            lower.contains("m-pen") ||
            lower.contains("magicpen") ||
            lower.contains("magic-pen") ||
            lower.contains("magic_pen") ||
            lower.contains("honorpen") ||
            lower.contains("honor-pen") ||
            lower.contains("honor_pen") ||
            lower.contains("hn_pen") ||
            lower.contains("hw_pen") ||
            lower.contains("ble_pen") ||
            lower.contains("bt_pen") ||
            lower.contains("smartpen") ||
            lower.contains("smart-pen") ||
            lower.contains("smart_pen") ||
            lower.contains("activepen") ||
            lower.contains("active-pen") ||
            lower.contains("active_pen")
    }

    private fun isStylusDeviceName(name: String): Boolean {
        if (isStrongStylusDeviceName(name)) {
            return true
        }
        val lower = name.lowercase(java.util.Locale.ROOT)
        var start = 0
        val len = lower.length
        while (start < len) {
            while (start < len && !isAsciiAlnum(lower[start])) {
                start++
            }
            var end = start
            while (end < len && isAsciiAlnum(lower[end])) {
                end++
            }
            if (end - start == 3 &&
                lower[start] == 'p' &&
                lower[start + 1] == 'e' &&
                lower[start + 2] == 'n'
            ) {
                return true
            }
            start = end + 1
        }
        return false
    }

    private fun isAsciiAlnum(ch: Char): Boolean {
        return (ch in 'a'..'z') || (ch in '0'..'9')
    }

    private fun hasStylusButtonKeys(dev: InputDevice): Boolean {
        if (Build.VERSION.SDK_INT < 34 ||
            dev.isVirtual ||
            dev.id < 0 ||
            dev.keyboardType == InputDevice.KEYBOARD_TYPE_ALPHABETIC
        ) {
            return false
        }
        return try {
            dev.hasKeys(*STYLUS_BUTTON_KEY_CODES).any { it }
        } catch (_: Throwable) {
            false
        }
    }

    private fun isStylusKeySource(ev: KeyEvent): Boolean {
        val evSource = ev.source
        if ((evSource and InputDevice.SOURCE_STYLUS) == InputDevice.SOURCE_STYLUS ||
            (evSource and InputDevice.SOURCE_BLUETOOTH_STYLUS) == InputDevice.SOURCE_BLUETOOTH_STYLUS
        ) {
            return true
        }
        val dev = ev.device ?: return false
        if (dev.isVirtual || dev.id < 0) {
            return false
        }
        val devSources = dev.sources
        if ((devSources and InputDevice.SOURCE_STYLUS) == InputDevice.SOURCE_STYLUS ||
            (devSources and InputDevice.SOURCE_BLUETOOTH_STYLUS) == InputDevice.SOURCE_BLUETOOTH_STYLUS ||
            hasStylusButtonKeys(dev) ||
            isStrongStylusDeviceName(dev.name)
        ) {
            return true
        }
        return dev.keyboardType != InputDevice.KEYBOARD_TYPE_ALPHABETIC && isStylusDeviceName(dev.name)
    }

    private fun isDiagnosticNonStylusKey(keyCode: Int, scanCode: Int): Boolean {
        return (keyCode == KeyEvent.KEYCODE_UNKNOWN && scanCode != 0) ||
            keyCode > KEYCODE_F24 ||
            keyCode in KEYCODE_F1..KEYCODE_F12 ||
            keyCode in KEYCODE_F13..KEYCODE_F24 ||
            keyCode in KEYCODE_BUTTON_1..KEYCODE_BUTTON_16 ||
            keyCode in KEYCODE_BUTTON_A..KEYCODE_BUTTON_Z ||
            keyCode in KEYCODE_PROG_RED..KEYCODE_PROG_BLUE ||
            keyCode in KeyEvent.KEYCODE_STEM_PRIMARY..KeyEvent.KEYCODE_STEM_3 ||
            keyCode == KEYCODE_TV_SATELLITE_SERVICE ||
            keyCode == KeyEvent.KEYCODE_PAGE_UP ||
            keyCode == KeyEvent.KEYCODE_PAGE_DOWN ||
            keyCode in KEYCODE_MEDIA_PLAY_PAUSE..KEYCODE_MEDIA_FAST_FORWARD ||
            keyCode == KEYCODE_CAMERA ||
            keyCode == KEYCODE_ASSIST ||
            keyCode == KEYCODE_FORWARD ||
            isStylusScanCode(scanCode)
    }

    private fun maybeForwardStylusKeyEvent(ev: KeyEvent): Boolean {
        val action = ev.action
        if (action != KeyEvent.ACTION_DOWN && action != KeyEvent.ACTION_UP) {
            return false
        }
        val keyCode = ev.keyCode
        val scanCode = ev.scanCode
        val dev = ev.device
        val unconditional = keyCode in KEYCODE_STYLUS_BUTTON_PRIMARY..KEYCODE_STYLUS_BUTTON_TAIL ||
            keyCode == KEYCODE_OEM_STYLUS_DOUBLE_TAP ||
            scanCode == SCAN_BTN_STYLUS ||
            scanCode == SCAN_BTN_STYLUS2 ||
            scanCode == SCAN_BTN_STYLUS3 ||
            scanCode == SCAN_BTN_TOOL_RUBBER ||
            (keyCode == KeyEvent.KEYCODE_UNKNOWN && isStylusScanCode(scanCode))
        if (!unconditional) {
            val fromStylus = isStylusKeySource(ev)
            if (!fromStylus) {
                if (ev.repeatCount == 0 && isDiagnosticNonStylusKey(keyCode, scanCode)) {
                    Log.d(
                        TAG_STYLUS,
                        "non-stylus keyCode=$keyCode scanCode=$scanCode action=$action src=${ev.source} devId=${ev.deviceId} dev=${dev?.name} devSrc=${dev?.sources} kb=${dev?.keyboardType} virt=${dev?.isVirtual}",
                    )
                }
                return false
            }
            val isCandidate = keyCode == KEYCODE_CAMERA ||
                keyCode in KEYCODE_MEDIA_PLAY_PAUSE..KEYCODE_MEDIA_PREVIOUS ||
                keyCode == KeyEvent.KEYCODE_PAGE_UP ||
                keyCode == KeyEvent.KEYCODE_PAGE_DOWN ||
                keyCode in KEYCODE_BUTTON_A..KEYCODE_BUTTON_Z ||
                keyCode == KEYCODE_FORWARD ||
                keyCode in KEYCODE_F1..KEYCODE_F12 ||
                keyCode in KEYCODE_PROG_RED..KEYCODE_PROG_BLUE ||
                keyCode in KEYCODE_BUTTON_1..KEYCODE_BUTTON_16 ||
                keyCode == KEYCODE_ASSIST ||
                keyCode == KEYCODE_TV_SATELLITE_SERVICE ||
                keyCode in KeyEvent.KEYCODE_STEM_PRIMARY..KeyEvent.KEYCODE_STEM_3 ||
                keyCode in KEYCODE_F13..KEYCODE_F24 ||
                keyCode > KEYCODE_F24 ||
                isStylusScanCode(scanCode) ||
                scanCode == SCAN_BTN_SIDE ||
                scanCode == SCAN_BTN_EXTRA ||
                (keyCode == KeyEvent.KEYCODE_UNKNOWN && scanCode > 0 && !isLinuxDigiNonButtonToolScanCode(scanCode))
            if (!isCandidate) {
                Log.d(
                    TAG_STYLUS,
                    "unforwarded stylus keyCode=$keyCode scanCode=$scanCode action=$action src=${ev.source} devId=${ev.deviceId} dev=${dev?.name} devSrc=${dev?.sources} kb=${dev?.keyboardType} virt=${dev?.isVirtual}",
                )
                return false
            }
        }
        val handled = safeNativeCallResult(false) {
            nativeOnStylusKeyEvent(
                keyCode,
                scanCode,
                action,
                ev.repeatCount,
                ev.isCanceled,
                !unconditional,
                ev.downTime,
                ev.eventTime,
            )
        }
        Log.d(
            TAG_STYLUS,
            "forward keyCode=$keyCode scanCode=$scanCode action=$action repeat=${ev.repeatCount} uncond=$unconditional handled=$handled src=${ev.source} devId=${ev.deviceId} dev=${dev?.name} devSrc=${dev?.sources} kb=${dev?.keyboardType} virt=${dev?.isVirtual}",
        )
        return handled
    }

    private fun findPreferredPointerIndex(ev: MotionEvent): Int {
        val count = ev.pointerCount
        for (i in 0 until count) {
            if (isStylusToolType(ev.getToolType(i))) {
                return i
            }
        }
        return 0
    }

    private fun requestMaxRefreshRate() {
        try {
            val activeDisplay: Display? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                display
            } else {
                @Suppress("DEPRECATION")
                windowManager.defaultDisplay
            }
            val displayObj = activeDisplay ?: return
            val currentMode = displayObj.mode ?: return
            var bestMode = currentMode
            for (mode in displayObj.supportedModes) {
                if (mode.physicalWidth == currentMode.physicalWidth &&
                    mode.physicalHeight == currentMode.physicalHeight &&
                    mode.refreshRate > bestMode.refreshRate
                ) {
                    bestMode = mode
                }
            }
            val attrs = window.attributes
            if (attrs.preferredDisplayModeId != bestMode.modeId ||
                attrs.preferredRefreshRate != bestMode.refreshRate
            ) {
                attrs.preferredDisplayModeId = bestMode.modeId
                attrs.preferredRefreshRate = bestMode.refreshRate
                window.attributes = attrs
            }
        } catch (_: Throwable) {
        }
    }

    private fun enableUnbufferedStylusDispatch() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
        try {
            window.decorView.requestUnbufferedDispatch(InputDevice.SOURCE_STYLUS)
            findViewById<View>(android.R.id.content)
                ?.requestUnbufferedDispatch(InputDevice.SOURCE_STYLUS)
        } catch (_: Throwable) {
        }
    }

    private fun maybeRequestUnbufferedDispatch(ev: MotionEvent) {
        val actionMasked = ev.actionMasked
        if (actionMasked != MotionEvent.ACTION_DOWN &&
            actionMasked != MotionEvent.ACTION_POINTER_DOWN &&
            actionMasked != MotionEvent.ACTION_HOVER_ENTER
        ) {
            return
        }
        val pointerIdx = if (actionMasked == MotionEvent.ACTION_POINTER_DOWN) {
            ev.actionIndex
        } else {
            findPreferredPointerIndex(ev)
        }
        val validIndex = pointerIdx >= 0 && pointerIdx < ev.pointerCount
        val isStylus = isStylusMotionSource(ev) ||
            (validIndex && isStylusToolType(ev.getToolType(pointerIdx)))
        if (!isStylus) return
        try {
            window.decorView.requestUnbufferedDispatch(ev)
        } catch (_: Throwable) {
        }
    }

    private fun forwardPointerAtIndex(
        ev: MotionEvent,
        pointerIdx: Int,
        actionMasked: Int,
        originX: Float,
        originY: Float,
    ): Boolean {
        if (pointerIdx < 0 || pointerIdx >= ev.pointerCount) return false

        val rawToolType = ev.getToolType(pointerIdx)
        val isButtonAction = actionMasked == MotionEvent.ACTION_BUTTON_PRESS ||
            actionMasked == MotionEvent.ACTION_BUTTON_RELEASE
        val buttonState = ev.buttonState
        val actionButton = if (isButtonAction) ev.actionButton else 0
        val toolType = normalizeStylusToolType(
            ev,
            rawToolType,
            actionMasked,
            buttonState,
            actionButton,
        )
        val pointerId = ev.getPointerId(pointerIdx)
        var flags = ev.flags
        val isStylus = isStylusToolType(toolType)
        if (!isStylus) {
            val evSrc = ev.source
            val isTouchpad = (evSrc and InputDevice.SOURCE_TOUCHPAD) == InputDevice.SOURCE_TOUCHPAD
            val isTrackball = (evSrc and InputDevice.SOURCE_TRACKBALL) == InputDevice.SOURCE_TRACKBALL
            if (isTouchpad) {
                flags = flags or MOTION_FLAG_SOURCE_TOUCHPAD
            } else if (isTrackball) {
                flags = flags or MOTION_FLAG_SOURCE_TRACKPOINT
            }
        }
        val pointerCount = ev.pointerCount
        val isEraserTool = toolType == MotionEvent.TOOL_TYPE_ERASER

        if (isStylus && actionMasked == MotionEvent.ACTION_MOVE) {
            val historyCount = ev.historySize
            for (h in 0 until historyCount) {
                safeNativeCall {
                    nativeOnStylusSample(
                        ev.getHistoricalX(pointerIdx, h) - originX,
                        ev.getHistoricalY(pointerIdx, h) - originY,
                        ev.getHistoricalPressure(pointerIdx, h),
                        ev.getHistoricalAxisValue(MotionEvent.AXIS_TILT, pointerIdx, h),
                        ev.getHistoricalAxisValue(MotionEvent.AXIS_ORIENTATION, pointerIdx, h),
                        ev.getHistoricalAxisValue(MotionEvent.AXIS_DISTANCE, pointerIdx, h),
                        pointerId,
                        ACTION_HISTORICAL_MOVE,
                        toolType,
                        buttonState,
                        0,
                        flags,
                        pointerCount,
                        ev.getHistoricalEventTime(h),
                    )
                }
            }
        }

        if (isButtonAction ||
            buttonState != lastLoggedMotionButtonState ||
            (isStylus && isEraserTool != lastLoggedStylusEraserTool)
        ) {
            Log.d(
                TAG_STYLUS,
                "motion action=$actionMasked rawTool=$rawToolType tool=$toolType btnState=$buttonState actBtn=$actionButton src=${ev.source} devId=${ev.deviceId} dev=${ev.device?.name} devSrc=${ev.device?.sources} flags=$flags",
            )
            lastLoggedMotionButtonState = buttonState
            if (isStylus) {
                lastLoggedStylusEraserTool = isEraserTool
            }
        }

        safeNativeCall {
            nativeOnStylusSample(
                ev.getX(pointerIdx) - originX,
                ev.getY(pointerIdx) - originY,
                ev.getPressure(pointerIdx),
                ev.getAxisValue(MotionEvent.AXIS_TILT, pointerIdx),
                ev.getAxisValue(MotionEvent.AXIS_ORIENTATION, pointerIdx),
                ev.getAxisValue(MotionEvent.AXIS_DISTANCE, pointerIdx),
                pointerId,
                actionMasked,
                toolType,
                buttonState,
                actionButton,
                flags,
                pointerCount,
                ev.eventTime,
            )
        }
        return isStylus && isButtonAction
    }

    private fun forwardMotionEvent(ev: MotionEvent): Boolean {
        var originX = 0f
        var originY = 0f
        findViewById<View>(android.R.id.content)?.let { content ->
            content.getLocationInWindow(contentOrigin)
            originX = contentOrigin[0].toFloat()
            originY = contentOrigin[1].toFloat()
        }

        val actionMasked = ev.actionMasked
        if (actionMasked == MotionEvent.ACTION_CANCEL) {
            for (idx in 0 until ev.pointerCount) {
                forwardPointerAtIndex(ev, idx, actionMasked, originX, originY)
            }
            return false
        }

        val pointerIdx = when (actionMasked) {
            // Contact transitions belong to the action pointer. Preferring a hovering stylus here
            // can misattribute a finger down/up to the pen when both tool types share an event.
            MotionEvent.ACTION_DOWN,
            MotionEvent.ACTION_POINTER_DOWN,
            MotionEvent.ACTION_UP,
            MotionEvent.ACTION_POINTER_UP -> ev.actionIndex
            else -> findPreferredPointerIndex(ev)
        }
        return forwardPointerAtIndex(ev, pointerIdx, actionMasked, originX, originY)
    }

    private fun dispatchStylusDeviceInventory() {
        if (!rustBridgeReady) return
        val im = getSystemService(Context.INPUT_SERVICE) as? InputManager ?: return
        val primaryEntries = StringBuilder()
        val buttonOnlyEntries = StringBuilder()
        val diagDevices = StringBuilder()
        val seenNames = HashSet<String>()
        for (id in im.inputDeviceIds) {
            if (id < 0) continue
            val dev = im.getInputDevice(id) ?: continue
            if (dev.isVirtual) continue
            val sources = dev.sources
            val hasStylusSource =
                (sources and InputDevice.SOURCE_STYLUS) == InputDevice.SOURCE_STYLUS ||
                    (sources and InputDevice.SOURCE_BLUETOOTH_STYLUS) == InputDevice.SOURCE_BLUETOOTH_STYLUS
            val stylusKeys = hasStylusButtonKeys(dev)
            val hasButtonKeys = !hasStylusSource && stylusKeys
            val isDiagSource = hasStylusSource ||
                stylusKeys ||
                (sources and InputDevice.SOURCE_KEYBOARD) == InputDevice.SOURCE_KEYBOARD ||
                (sources and InputDevice.SOURCE_MOUSE) == InputDevice.SOURCE_MOUSE ||
                (sources and InputDevice.SOURCE_MOUSE_RELATIVE) == InputDevice.SOURCE_MOUSE_RELATIVE
            val cleanName = dev.name.replace('\n', ' ').replace('|', ' ').trim()
            if (isDiagSource) {
                val isExt = Build.VERSION.SDK_INT >= 29 && dev.isExternal
                if (diagDevices.isNotEmpty()) diagDevices.append(';')
                diagDevices.append(id)
                    .append('=')
                    .append(cleanName)
                    .append("(src=").append(sources)
                    .append(",kb=").append(dev.keyboardType)
                    .append(",ext=").append(isExt)
                    .append(",sk=").append(stylusKeys)
                    .append(')')
            }
            if (!hasStylusSource && !hasButtonKeys) continue
            val kind = if (Build.VERSION.SDK_INT >= 29 && dev.isExternal) {
                "external"
            } else {
                "integrated"
            }
            if (cleanName.isNotEmpty() && seenNames.add(cleanName)) {
                val target = if (hasStylusSource) primaryEntries else buttonOnlyEntries
                target.append(cleanName).append('|').append(kind).append('\n')
            }
        }
        primaryEntries.append(buttonOnlyEntries)
        val summary = primaryEntries.toString()
        Log.d(TAG_STYLUS, "devices=${summary.replace('\n', ',')} all=[$diagDevices]")
        safeNativeCall { nativeOnStylusDevicesChanged(summary) }
    }

    private class PdfBytesPrintDocumentAdapter(
        private val docName: String,
        private val pdfBytes: ByteArray,
        private val pageCount: Int,
    ) : PrintDocumentAdapter() {
        override fun onLayout(
            oldAttributes: PrintAttributes?,
            newAttributes: PrintAttributes,
            cancellationSignal: CancellationSignal?,
            callback: LayoutResultCallback,
            extras: Bundle?,
        ) {
            if (cancellationSignal?.isCanceled == true) {
                callback.onLayoutCancelled()
                return
            }
            val info = PrintDocumentInfo.Builder("$docName.pdf")
                .setContentType(PrintDocumentInfo.CONTENT_TYPE_DOCUMENT)
                .setPageCount(pageCount)
                .build()
            callback.onLayoutFinished(info, true)
        }

        override fun onWrite(
            pages: Array<out PageRange>,
            destination: ParcelFileDescriptor,
            cancellationSignal: CancellationSignal?,
            callback: WriteResultCallback,
        ) {
            if (cancellationSignal?.isCanceled == true) {
                callback.onWriteCancelled()
                return
            }
            try {
                FileOutputStream(destination.fileDescriptor).use { out ->
                    var offset = 0
                    val chunkSize = 16 * 1024
                    while (offset < pdfBytes.size) {
                        if (cancellationSignal?.isCanceled == true) {
                            callback.onWriteCancelled()
                            return
                        }
                        val len = min(chunkSize, pdfBytes.size - offset)
                        out.write(pdfBytes, offset, len)
                        offset += len
                    }
                    out.flush()
                }
                callback.onWriteFinished(arrayOf(PageRange.ALL_PAGES))
            } catch (t: Throwable) {
                callback.onWriteFailed(t.message ?: "Failed writing print PDF stream")
            }
        }
    }

    private fun getOrCreateE2eeWrappingKey(): SecretKey {
        val alias = "papercraft_e2ee_wrap_v1"
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        val existing = ks.getKey(alias, null) as? SecretKey
        if (existing != null) return existing
        val spec = KeyGenParameterSpec.Builder(
            alias,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .setRandomizedEncryptionRequired(true)
            .build()
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
            .apply { init(spec) }
            .generateKey()
    }

    private fun e2eePrefs() = getSharedPreferences("papercraft_e2ee_wrapped", Context.MODE_PRIVATE)

    @Suppress("unused")
    fun keystoreStoreSecret(accountKey: String, secretB64: String): String {
        return try {
            val cleanKey = accountKey.trim()
            if (cleanKey.isEmpty() || secretB64.isEmpty()) {
                return "ERR:Invalid account key or secret"
            }
            val plain = Base64.decode(secretB64, Base64.DEFAULT)
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.ENCRYPT_MODE, getOrCreateE2eeWrappingKey())
            val ivB64 = Base64.encodeToString(cipher.iv, Base64.NO_WRAP)
            val ctB64 = Base64.encodeToString(cipher.doFinal(plain), Base64.NO_WRAP)
            plain.fill(0)
            val ok = e2eePrefs().edit().putString(cleanKey, "$ivB64:$ctB64").commit()
            if (ok) "OK" else "ERR:Could not persist wrapped key"
        } catch (t: Throwable) {
            "ERR:${t.message ?: "Keystore store failed"}"
        }
    }

    @Suppress("unused")
    fun keystoreLoadSecret(accountKey: String): String {
        return try {
            val cleanKey = accountKey.trim()
            if (cleanKey.isEmpty()) return "NOT_FOUND"
            val stored = e2eePrefs().getString(cleanKey, null) ?: return "NOT_FOUND"
            val parts = stored.split(':', limit = 2)
            if (parts.size != 2) return "NOT_FOUND"
            val iv = Base64.decode(parts[0], Base64.NO_WRAP)
            val ct = Base64.decode(parts[1], Base64.NO_WRAP)
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.DECRYPT_MODE, getOrCreateE2eeWrappingKey(), GCMParameterSpec(128, iv))
            val plain = cipher.doFinal(ct)
            val out = Base64.encodeToString(plain, Base64.NO_WRAP)
            plain.fill(0)
            "OK:$out"
        } catch (t: Throwable) {
            "ERR:${t.message ?: "Keystore load failed"}"
        }
    }

    @Suppress("unused")
    fun keystoreDeleteSecret(accountKey: String): String {
        return try {
            val cleanKey = accountKey.trim()
            if (cleanKey.isNotEmpty()) {
                e2eePrefs().edit().remove(cleanKey).commit()
            }
            "OK"
        } catch (t: Throwable) {
            "ERR:${t.message ?: "Keystore delete failed"}"
        }
    }

    private inline fun safeNativeCall(block: () -> Unit) {
        try {
            block()
        } catch (_: UnsatisfiedLinkError) {
        }
    }

    private inline fun <T> safeNativeCallResult(defaultValue: T, block: () -> T): T {
        return try {
            block()
        } catch (_: UnsatisfiedLinkError) {
            defaultValue
        }
    }
}
