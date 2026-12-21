@file:Suppress("DEPRECATION")

package com.tessera.platform

import android.app.Activity
import android.app.Fragment
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ResolveInfo
import android.graphics.Rect
import android.os.Build
import android.os.Bundle
import android.view.ActionMode
import android.view.HapticFeedbackConstants
import android.view.Menu
import android.view.MenuItem
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup
import java.util.WeakHashMap

object TextContextMenuPlugin {
    private const val ACTION_DISMISSED = 0
    private const val ACTION_CUT = 1
    private const val ACTION_COPY = 2
    private const val ACTION_PASTE = 3
    private const val ACTION_SELECT_ALL = 4
    private const val ACTION_REPLACE_SELECTION = 5

    private const val MENU_ORDER_CUT = 1
    private const val MENU_ORDER_COPY = 2
    private const val MENU_ORDER_PASTE = 3
    private const val MENU_ORDER_SELECT_ALL = 4
    private const val MENU_ORDER_SHARE = 5
    private const val MENU_ORDER_PROCESS_TEXT_BASE = 100
    private const val MENU_ID_PROCESS_TEXT_BASE = 0x1000

    private const val FRAGMENT_TAG = "com.tessera.platform.process_text_result"
    private const val REQUEST_PROCESS_TEXT = 0x5445

    private class MenuSession {
        var hostId: Long = 0L
        var sessionId: Long = 0L
        var actionMode: ActionMode? = null
        var anchorView: View? = null
        var offsetX: Int = 0
        var offsetY: Int = 0
        var left: Int = 0
        var top: Int = 0
        var right: Int = 2
        var bottom: Int = 2
        var selectedText: String = ""
        var canCut: Boolean = false
        var canCopy: Boolean = false
        var canPaste: Boolean = false
        var canSelectAll: Boolean = false
        var readOnly: Boolean = false
        val processTextTargets = mutableListOf<ResolveInfo>()
    }

    private val sessions = WeakHashMap<Activity, MenuSession>()

    @JvmStatic
    external fun nativeOnMenuAction(
        hostId: Long,
        sessionId: Long,
        action: Int,
        replacement: String?,
    )

    @JvmStatic
    fun showOrUpdate(
        activity: Activity,
        hostId: Long,
        sessionId: Long,
        left: Float,
        top: Float,
        right: Float,
        bottom: Float,
        selectedText: String,
        canCut: Boolean,
        canCopy: Boolean,
        canPaste: Boolean,
        canSelectAll: Boolean,
        readOnly: Boolean,
        haptic: Boolean,
    ) {
        activity.runOnUiThread {
            if (activity.isFinishing || activity.isDestroyed) {
                return@runOnUiThread
            }
            val decorView = activity.window?.decorView ?: return@runOnUiThread
            val surfaceView = findSurfaceView(decorView)
            val anchorView = surfaceView ?: decorView

            if (haptic) {
                anchorView.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
            }

            if (!canCut && !canCopy && !canPaste && !canSelectAll) {
                dismissCurrent(activity)
                return@runOnUiThread
            }

            val session = sessions.getOrPut(activity) { MenuSession() }
            val structureChanged = session.actionMode == null ||
                session.canCut != canCut ||
                session.canCopy != canCopy ||
                session.canPaste != canPaste ||
                session.canSelectAll != canSelectAll ||
                session.readOnly != readOnly ||
                (session.selectedText.isEmpty() != selectedText.isEmpty())

            session.hostId = hostId
            session.sessionId = sessionId
            session.anchorView = anchorView
            session.offsetX = 0
            session.offsetY = 0
            if (surfaceView != null && anchorView !== surfaceView) {
                val surfaceLoc = IntArray(2)
                val anchorLoc = IntArray(2)
                surfaceView.getLocationInWindow(surfaceLoc)
                anchorView.getLocationInWindow(anchorLoc)
                session.offsetX = surfaceLoc[0] - anchorLoc[0]
                session.offsetY = surfaceLoc[1] - anchorLoc[1]
            }

            val clampedLeft = left.toInt()
            val clampedTop = top.toInt()
            session.left = clampedLeft
            session.top = clampedTop
            session.right = maxOf(clampedLeft + 2, right.toInt())
            session.bottom = maxOf(clampedTop + 2, bottom.toInt())
            session.selectedText = selectedText
            session.canCut = canCut
            session.canCopy = canCopy
            session.canPaste = canPaste
            session.canSelectAll = canSelectAll
            session.readOnly = readOnly

            val activeMode = session.actionMode
            if (activeMode != null) {
                if (structureChanged) {
                    activeMode.invalidate()
                }
                activeMode.invalidateContentRect()
                return@runOnUiThread
            }

            val callback = createCallback(activity, session)
            var started = anchorView.startActionMode(callback, ActionMode.TYPE_FLOATING)
            if (started == null && anchorView !== decorView) {
                val surfaceLoc = IntArray(2)
                val decorLoc = IntArray(2)
                anchorView.getLocationInWindow(surfaceLoc)
                decorView.getLocationInWindow(decorLoc)
                session.anchorView = decorView
                session.offsetX = surfaceLoc[0] - decorLoc[0]
                session.offsetY = surfaceLoc[1] - decorLoc[1]
                started = decorView.startActionMode(callback, ActionMode.TYPE_FLOATING)
            }
            session.actionMode = started
            started?.invalidateContentRect()
        }
    }

    @JvmStatic
    fun hide(activity: Activity) {
        activity.runOnUiThread {
            dismissCurrent(activity)
        }
    }

    @JvmStatic
    fun performHaptic(activity: Activity, kind: Int) {
        activity.runOnUiThread {
            if (activity.isFinishing || activity.isDestroyed) {
                return@runOnUiThread
            }
            val decorView = activity.window?.decorView ?: return@runOnUiThread
            val anchorView = findSurfaceView(decorView) ?: decorView
            val code = if (kind == 1) {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O_MR1) {
                    HapticFeedbackConstants.TEXT_HANDLE_MOVE
                } else {
                    HapticFeedbackConstants.CLOCK_TICK
                }
            } else {
                HapticFeedbackConstants.LONG_PRESS
            }
            anchorView.performHapticFeedback(code)
        }
    }

    private fun dismissCurrent(activity: Activity) {
        val session = sessions[activity] ?: return
        val mode = session.actionMode
        session.actionMode = null
        mode?.finish()
    }

    private fun findSurfaceView(root: View): SurfaceView? {
        if (root is SurfaceView) {
            return root
        }
        if (root is ViewGroup) {
            for (i in 0 until root.childCount) {
                val found = findSurfaceView(root.getChildAt(i))
                if (found != null) {
                    return found
                }
            }
        }
        return null
    }

    private fun createCallback(activity: Activity, session: MenuSession): ActionMode.Callback2 {
        return object : ActionMode.Callback2() {
            override fun onCreateActionMode(mode: ActionMode, menu: Menu): Boolean {
                populateMenu(activity, session, menu)
                return menu.size() > 0
            }

            override fun onPrepareActionMode(mode: ActionMode, menu: Menu): Boolean {
                menu.clear()
                populateMenu(activity, session, menu)
                return true
            }

            override fun onActionItemClicked(mode: ActionMode, item: MenuItem): Boolean {
                val hostId = session.hostId
                val sessionId = session.sessionId
                when (item.itemId) {
                    android.R.id.cut -> {
                        session.actionMode = null
                        nativeOnMenuAction(hostId, sessionId, ACTION_CUT, null)
                        mode.finish()
                        return true
                    }
                    android.R.id.copy -> {
                        session.actionMode = null
                        nativeOnMenuAction(hostId, sessionId, ACTION_COPY, null)
                        mode.finish()
                        return true
                    }
                    android.R.id.paste -> {
                        session.actionMode = null
                        nativeOnMenuAction(hostId, sessionId, ACTION_PASTE, null)
                        mode.finish()
                        return true
                    }
                    android.R.id.selectAll -> {
                        nativeOnMenuAction(hostId, sessionId, ACTION_SELECT_ALL, null)
                        return true
                    }
                    android.R.id.shareText -> {
                        if (session.selectedText.isNotEmpty()) {
                            val sendIntent = Intent(Intent.ACTION_SEND).apply {
                                type = "text/plain"
                                putExtra(Intent.EXTRA_TEXT, session.selectedText)
                            }
                            runCatching {
                                activity.startActivity(Intent.createChooser(sendIntent, null))
                            }
                        }
                        mode.finish()
                        return true
                    }
                    else -> {
                        val index = item.itemId - MENU_ID_PROCESS_TEXT_BASE
                        if (index in session.processTextTargets.indices && session.selectedText.isNotEmpty()) {
                            launchProcessText(
                                activity,
                                session.processTextTargets[index],
                                hostId,
                                sessionId,
                                session.selectedText,
                                session.readOnly,
                            )
                            mode.finish()
                            return true
                        }
                    }
                }
                return false
            }

            override fun onDestroyActionMode(mode: ActionMode) {
                if (session.actionMode === mode) {
                    session.actionMode = null
                    nativeOnMenuAction(session.hostId, session.sessionId, ACTION_DISMISSED, null)
                }
            }

            override fun onGetContentRect(mode: ActionMode, view: View, outRect: Rect) {
                val left = session.left + session.offsetX
                val top = session.top + session.offsetY
                val right = maxOf(left + 2, session.right + session.offsetX)
                val bottom = maxOf(top + 2, session.bottom + session.offsetY)
                outRect.set(left, top, right, bottom)
            }
        }
    }

    private fun populateMenu(activity: Activity, session: MenuSession, menu: Menu) {
        if (session.canCut) {
            menu.add(Menu.NONE, android.R.id.cut, MENU_ORDER_CUT, android.R.string.cut)
                .setShowAsAction(MenuItem.SHOW_AS_ACTION_ALWAYS)
        }
        if (session.canCopy) {
            menu.add(Menu.NONE, android.R.id.copy, MENU_ORDER_COPY, android.R.string.copy)
                .setShowAsAction(MenuItem.SHOW_AS_ACTION_ALWAYS)
        }
        if (session.canPaste) {
            menu.add(Menu.NONE, android.R.id.paste, MENU_ORDER_PASTE, android.R.string.paste)
                .setShowAsAction(MenuItem.SHOW_AS_ACTION_ALWAYS)
        }
        if (session.canSelectAll) {
            menu.add(
                Menu.NONE,
                android.R.id.selectAll,
                MENU_ORDER_SELECT_ALL,
                android.R.string.selectAll,
            ).setShowAsAction(MenuItem.SHOW_AS_ACTION_IF_ROOM)
        }
        if (session.canCopy && session.selectedText.isNotEmpty()) {
            menu.add(
                Menu.NONE,
                android.R.id.shareText,
                MENU_ORDER_SHARE,
                resolveShareLabel(activity),
            ).setShowAsAction(MenuItem.SHOW_AS_ACTION_IF_ROOM)
        }

        session.processTextTargets.clear()
        if (session.selectedText.isNotEmpty() && (session.canCopy || !session.readOnly)) {
            val query = createBaseProcessTextIntent()
            val pm = activity.packageManager
            val resolved = runCatching {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    pm.queryIntentActivities(query, PackageManager.ResolveInfoFlags.of(0))
                } else {
                    @Suppress("DEPRECATION")
                    pm.queryIntentActivities(query, 0)
                }
            }.getOrDefault(emptyList())

            for ((index, info) in resolved.withIndex()) {
                val label = info.loadLabel(pm)
                if (label.isNullOrBlank()) continue
                session.processTextTargets.add(info)
                val targetIndex = session.processTextTargets.lastIndex
                menu.add(
                    Menu.NONE,
                    MENU_ID_PROCESS_TEXT_BASE + targetIndex,
                    MENU_ORDER_PROCESS_TEXT_BASE + index,
                    label,
                ).setShowAsAction(MenuItem.SHOW_AS_ACTION_IF_ROOM)
            }
        }
    }

    private fun resolveShareLabel(activity: Activity): CharSequence {
        val res = activity.resources
        val id = res.getIdentifier("share", "string", "android")
        return if (id != 0) {
            runCatching { res.getText(id) }.getOrDefault("Share")
        } else {
            "Share"
        }
    }

    private fun createBaseProcessTextIntent(): Intent {
        return Intent(Intent.ACTION_PROCESS_TEXT).apply {
            type = "text/plain"
        }
    }

    private fun launchProcessText(
        activity: Activity,
        info: ResolveInfo,
        hostId: Long,
        sessionId: Long,
        selectedText: String,
        readOnly: Boolean,
    ) {
        val intent = createBaseProcessTextIntent().apply {
            putExtra(Intent.EXTRA_PROCESS_TEXT, selectedText)
            putExtra(Intent.EXTRA_PROCESS_TEXT_READONLY, readOnly)
            setClassName(info.activityInfo.packageName, info.activityInfo.name)
        }
        if (readOnly) {
            runCatching { activity.startActivity(intent) }
            return
        }
        ProcessTextResultFragment.launch(activity, hostId, sessionId, intent)
    }

    @Suppress("DEPRECATION")
    class ProcessTextResultFragment : Fragment() {
        private var pendingHostId: Long = 0L
        private var pendingSessionId: Long = 0L

        @Deprecated("Deprecated in Java")
        override fun onCreate(savedInstanceState: Bundle?) {
            super.onCreate(savedInstanceState)
            retainInstance = true
        }

        fun dispatchIntent(hostId: Long, sessionId: Long, intent: Intent) {
            pendingHostId = hostId
            pendingSessionId = sessionId
            runCatching {
                startActivityForResult(intent, REQUEST_PROCESS_TEXT)
            }
        }

        @Deprecated("Deprecated in Java")
        override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
            super.onActivityResult(requestCode, resultCode, data)
            if (requestCode == REQUEST_PROCESS_TEXT && resultCode == Activity.RESULT_OK && data != null) {
                val replacement = data.getCharSequenceExtra(Intent.EXTRA_PROCESS_TEXT)?.toString()
                if (replacement != null) {
                    nativeOnMenuAction(
                        pendingHostId,
                        pendingSessionId,
                        ACTION_REPLACE_SELECTION,
                        replacement,
                    )
                }
            }
        }

        companion object {
            fun launch(activity: Activity, hostId: Long, sessionId: Long, intent: Intent) {
                val fm = activity.fragmentManager
                var fragment = fm.findFragmentByTag(FRAGMENT_TAG) as? ProcessTextResultFragment
                if (fragment == null) {
                    fragment = ProcessTextResultFragment()
                    fm.beginTransaction().add(fragment, FRAGMENT_TAG).commitNowAllowingStateLoss()
                }
                fragment.dispatchIntent(hostId, sessionId, intent)
            }
        }
    }
}
