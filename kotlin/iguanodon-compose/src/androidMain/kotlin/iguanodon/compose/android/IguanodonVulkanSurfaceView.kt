// Copyright 2026 Emilie Roberts
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.
//
// SPDX-License-Identifier: Apache-2.0

package iguanodon.compose.android

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.PixelFormat
import android.graphics.PorterDuff
import android.graphics.Rect
import android.os.Build
import android.text.InputType
import android.view.Choreographer
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.VelocityTracker
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import android.widget.FrameLayout
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.snapshots.ObserverHandle
import androidx.compose.runtime.snapshots.Snapshot
import iguanodon.compose.IguanodonCompositionHost
import iguanodon.compose.IguanodonFrameRateLimit
import iguanodon.compose.IguanodonPowerMode
import iguanodon.compose.IguanodonThemeMode
import iguanodon.compose.LocalIguanodonSession
import iguanodon.compose.bridge.IguanodonSession
import kotlinx.coroutines.Dispatchers
import java.nio.ByteBuffer

/**
 * Pure `compose.runtime` Android host container (`FrameLayout` + Vulkan `SurfaceView`)
 * for Iguanodon's Rust/Vulkan engine (`iguanodon-vk`).
 *
 * Drives `Recomposer` + `BroadcastFrameClock` + `IguanodonApplier` directly via Android's
 * `Choreographer` without requiring `androidx.compose.ui.platform.ComposeView` or `compose-ui`.
 *
 * Preserves all upstream Android porting improvements:
 * 1. **Edge-to-Edge WindowInsets Forwarding**: Calls `v.onApplyWindowInsets(insets)` at the end of
 *    `setOnApplyWindowInsetsListener` and forwards scaled `WindowInsets.statusBars`, `navigationBars`,
 *    and `displayCutout` into `IguanodonSession.setSafeInsets(...)`.
 * 2. **Phone Landscape Viewport Height Support**: Clamps `dpW` and `dpH` with `.coerceAtLeast(240)`
 *    in `onSizeChanged` so `360dp`–`420dp` landscape phone screens are never artificially inflated to `480dp`.
 * 3. **Automatic System Bar Icon Polarity Sync**: Listens to `session.onThemeModeChanged` and
 *    automatically updates status bar and navigation bar icon polarity (`Light` vs `Dark`) whenever
 *    `IguanodonThemeMode` switches between `Dark` and `Light`.
 */
class IguanodonVulkanSurfaceView(
    context: Context,
    ambientFps: Int = 10,
    interactiveFps: Int = 120,
    translucentSurface: Boolean = false,
    renderResolutionScale: Float = 1.0f,
    private val content: @Composable () -> Unit,
) : FrameLayout(context), SurfaceHolder.Callback, Choreographer.FrameCallback {

    val session = IguanodonSession(initialWidth = 1420f, initialHeight = 920f)
    val compositionHost = IguanodonCompositionHost(session = session, parentContext = Dispatchers.Main.immediate)
    private val backingSurfaceView = SurfaceView(context)
    private var rgbaBytes = ByteArray(1420 * 920 * 4)
    private var frameBitmap: Bitmap = Bitmap.createBitmap(1420, 920, Bitmap.Config.ARGB_8888)
    private var running = false
    private var windowVisible = true
    private var powerSuspended = false
    private var frameCallbackPosted = false
    private var isTouchDown = false
    private var isTranslucentBackdrop = translucentSurface
    private val monotonicOrigin = kotlin.time.TimeSource.Monotonic.markNow()
    private var lastFrameNanos = 0L
    private var interactiveUntilNanos = 0L
    private var needsImmediateFrame = true
    private var appliedSurfaceW = 0
    private var appliedSurfaceH = 0
    private var targetRenderW = 0
    private var targetRenderH = 0
    private var currentResolutionScale: Float = renderResolutionScale.coerceIn(0.35f, 1.0f)
    private var appliedHolderFormat = if (translucentSurface) PixelFormat.TRANSLUCENT else PixelFormat.OPAQUE
    private var attachedSurface: android.view.Surface? = null
    private var attachedSurfaceW = 0
    private var attachedSurfaceH = 0
    private var attachedTranslucent = translucentSurface
    private var longPressTriggeredOnCurrentTouch = false
    private var touchDraggingOrIntercepted = false
    private var touchDownLogicalX = 0f
    private var touchDownLogicalY = 0f
    private var prevTouchLogicalX = 0f
    private var prevTouchLogicalY = 0f
    private var rawInsetsPx = IntArray(4) // [left, top, right, bottom] in physical screen pixels
    private var snapshotWriteObserver: ObserverHandle? = null
    private var imeComposingLength: Int = 0

    fun showSoftKeyboard() {
        imeComposingLength = 0
        isFocusable = true
        isFocusableInTouchMode = true
        requestFocus()
        val imm = context.getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
        imm?.restartInput(this)
        val shown = imm?.showSoftInput(this, InputMethodManager.SHOW_IMPLICIT) == true
        if (!shown) {
            post {
                requestFocus()
                imm?.restartInput(this)
                imm?.showSoftInput(this, 0)
                if (Build.VERSION.SDK_INT >= 30) {
                    windowInsetsController?.show(WindowInsets.Type.ime())
                }
            }
        } else if (Build.VERSION.SDK_INT >= 30) {
            windowInsetsController?.show(WindowInsets.Type.ime())
        }
        boostInteractive(320L)
    }

    fun hideSoftKeyboard() {
        imeComposingLength = 0
        val imm = context.getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
        imm?.hideSoftInputFromWindow(windowToken, 0)
        if (Build.VERSION.SDK_INT >= 30) {
            windowInsetsController?.hide(WindowInsets.Type.ime())
        }
        boostInteractive(250L)
    }

    private val touchSlopLogical = 12f

    // --- Smooth scrolling: inertial fling after a pan, plus slider/scroll axis disambiguation ---
    private var velocityTracker: VelocityTracker? = null
    private var sliderAxisDecided = false
    private var flingVelX = 0f
    private var flingVelY = 0f
    private var flingLastX = 0f
    private var flingLastY = 0f
    private var flingLastFrameNanos = 0L
    private var flinging = false

    private val flingFrame = object : Runnable {
        override fun run() {
            if (!flinging) return
            val now = System.nanoTime()
            val dt = ((now - flingLastFrameNanos) / 1_000_000_000f).coerceIn(0.001f, 0.05f)
            flingLastFrameNanos = now
            val dx = flingVelX * dt
            val dy = flingVelY * dt
            if (kotlin.math.abs(dx) > 0.05f || kotlin.math.abs(dy) > 0.05f) {
                session.onScroll2D(flingLastX, flingLastY, dx, dy)
            }
            val decay = kotlin.math.exp(-3.4f * dt)
            flingVelX *= decay
            flingVelY *= decay
            boostInteractive(120L)
            if (kotlin.math.abs(flingVelX) < 25f && kotlin.math.abs(flingVelY) < 25f) {
                flinging = false
            } else {
                postOnAnimation(this)
            }
        }
    }

    private fun stopFling() {
        flinging = false
        removeCallbacks(flingFrame)
    }

    private fun startFlingFromTracker(x: Float, y: Float) {
        val vt = velocityTracker ?: return
        vt.computeCurrentVelocity(1000)
        val sx = session.viewportWidth.toFloat() / width.coerceAtLeast(1).toFloat()
        val sy = session.viewportHeight.toFloat() / height.coerceAtLeast(1).toFloat()
        // Content follows the finger, so scroll velocity is the negated finger velocity.
        val vx = -vt.xVelocity * sx
        val vy = -vt.yVelocity * sy
        if (kotlin.math.abs(vx) < 120f && kotlin.math.abs(vy) < 120f) return
        flingVelX = vx.coerceIn(-9000f, 9000f)
        flingVelY = vy.coerceIn(-9000f, 9000f)
        flingLastX = x
        flingLastY = y
        flingLastFrameNanos = System.nanoTime()
        flinging = true
        postOnAnimation(flingFrame)
    }
    private val longPressTimeoutMs = 460L
    private val longPressRunnable = Runnable {
        if (isTouchDown && !touchDraggingOrIntercepted && !longPressTriggeredOnCurrentTouch && running && !powerSuspended) {
            longPressTriggeredOnCurrentTouch = true
            boostInteractive(320L)
            session.onPointerDown(touchDownLogicalX, touchDownLogicalY, isRightClickOrLongPress = true)
        }
    }

    /**
     * Optional raw touch hook receiving `(event, logicalX, logicalY)`. Returning `true` consumes
     * the gesture (e.g. launcher horizontal page swipe, pinch-to-overview, or swipe-up app drawer).
     */
    var onRawTouchListener: ((MotionEvent, Float, Float) -> Boolean)? = null

    /**
     * Cancels any in-flight node press or pending `460ms` long-press runnable when an outer
     * host gesture (such as launcher hold-to-drag) takes ownership of the active touch stream.
     */
    fun cancelPendingClickAndLongPress() {
        removeCallbacks(longPressRunnable)
        if (!touchDraggingOrIntercepted) {
            touchDraggingOrIntercepted = true
            session.onPointerCancel()
        }
        boostInteractive(360L)
    }

    private var currentAmbientFps: Int = ambientFps.coerceIn(0, 120)
    private var currentInteractiveFps: Int = interactiveFps.coerceIn(15, 120)
    private var appliedSurfaceFrameRate: Float = -1f

    private fun updateSurfaceFrameRateVote(desiredHz: Float) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
        val surface = attachedSurface ?: backingSurfaceView.holder.surface
        if (surface == null || !surface.isValid) return
        val safeHz = desiredHz.coerceIn(0f, 120f)
        if (kotlin.math.abs(appliedSurfaceFrameRate - safeHz) < 0.1f) return
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                surface.setFrameRate(
                    safeHz,
                    android.view.Surface.FRAME_RATE_COMPATIBILITY_DEFAULT,
                    android.view.Surface.CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS,
                )
            } else {
                surface.setFrameRate(
                    safeHz,
                    android.view.Surface.FRAME_RATE_COMPATIBILITY_DEFAULT,
                )
            }
            appliedSurfaceFrameRate = safeHz
        } catch (_: Throwable) {
        }
    }

    private val ambientIntervalNanos: Long
        get() = if (currentAmbientFps <= 0) Long.MAX_VALUE else (1_000_000_000L / currentAmbientFps.toLong())

    private val interactiveIntervalNanos: Long
        get() = 1_000_000_000L / currentInteractiveFps.coerceIn(15, 120).toLong()

    private fun monoNanos(): Long = monotonicOrigin.elapsedNow().inWholeNanoseconds

    private fun scheduleNextFrameIfNeeded() {
        if (!running || !windowVisible || powerSuspended || frameCallbackPosted) return
        frameCallbackPosted = true
        Choreographer.getInstance().postFrameCallback(this)
    }

    fun boostInteractive(durationMs: Long = 320L) {
        interactiveUntilNanos = maxOf(interactiveUntilNanos, monoNanos() + durationMs * 1_000_000L)
        needsImmediateFrame = true
        if (!powerSuspended) {
            updateSurfaceFrameRateVote(currentInteractiveFps.toFloat())
            post { scheduleNextFrameIfNeeded() }
        }
    }

    fun requestRenderFrame() {
        needsImmediateFrame = true
        if (!powerSuspended) {
            post { scheduleNextFrameIfNeeded() }
        }
    }

    /**
     * Sets ambient idle FPS (`0` = strict zero-FPS idle sleep until state change or touch!).
     */
    fun setAmbientFps(fps: Int) {
        val clamped = fps.coerceIn(0, 120)
        if (currentAmbientFps != clamped) {
            currentAmbientFps = clamped
            if (!isTouchDown && monoNanos() >= interactiveUntilNanos) {
                updateSurfaceFrameRateVote(clamped.toFloat())
            }
            if (clamped > 0) {
                requestRenderFrame()
            }
        }
    }

    fun setInteractiveFps(fps: Int) {
        val clamped = fps.coerceIn(15, 120)
        if (currentInteractiveFps != clamped) {
            currentInteractiveFps = clamped
            if (isTouchDown || monoNanos() < interactiveUntilNanos) {
                updateSurfaceFrameRateVote(clamped.toFloat())
            }
        }
    }

    /**
     * Adjusts the physical Vulkan swapchain framebuffer resolution as a fraction of the host View's
     * natural physical pixel dimensions (`1.0f` = Native 1:1 physical pixels; `0.75f` = 75%; `0.50f` = 50%),
     * while keeping logical `dp` layout coordinates (`session.viewportWidth x session.viewportHeight`)
     * completely unchanged!
     */
    fun setRenderResolutionScale(scale: Float) {
        val clamped = scale.coerceIn(0.35f, 1.0f)
        if (kotlin.math.abs(currentResolutionScale - clamped) > 0.005f) {
            currentResolutionScale = clamped
            if (width > 0 && height > 0) {
                updateViewportAndBuffers(width, height)
                if (running) {
                    attachSurfaceIfNeeded(attachedSurface ?: backingSurfaceView.holder.surface)
                }
            }
            boostInteractive(300L)
        }
    }

    /**
     * Toggles translucent wallpaper show-through (`PixelFormat.TRANSLUCENT` + Vulkan `Color::TRANSPARENT` clear).
     */
    fun setTranslucentBackdrop(translucent: Boolean) {
        val desiredFormat = if (translucent) PixelFormat.TRANSLUCENT else PixelFormat.OPAQUE
        val polarityChanged = (isTranslucentBackdrop != translucent)
        isTranslucentBackdrop = translucent
        setBackgroundColor(Color.TRANSPARENT)
        session.setTransparentBackdrop(translucent)
        if (appliedHolderFormat != desiredFormat) {
            appliedHolderFormat = desiredFormat
            backingSurfaceView.holder.setFormat(desiredFormat)
        } else if (polarityChanged && running && attachedSurface != null) {
            attachSurfaceIfNeeded(attachedSurface)
        }
        boostInteractive(250L)
    }

    /**
     * Suspends 100% of CPU & GPU activity (`0.0 FPS`, zero `Choreographer` ticks, `vkDeviceWaitIdle`)
     * when the phone screen turns off or the host Activity stops.
     */
    fun setPowerSuspended(suspended: Boolean) {
        if (powerSuspended == suspended) return
        powerSuspended = suspended
        if (suspended) {
            isTouchDown = false
            touchDraggingOrIntercepted = false
            longPressTriggeredOnCurrentTouch = false
            removeCallbacks(longPressRunnable)
            frameCallbackPosted = false
            Choreographer.getInstance().removeFrameCallback(this)
            updateSurfaceFrameRateVote(0f)
            session.onPointerCancel()
            session.waitGpuIdle()
        } else {
            lastFrameNanos = 0L
            boostInteractive(280L)
        }
    }

    private fun mapTouchX(rawX: Float): Float =
        rawX * session.viewportWidth.toFloat() / width.coerceAtLeast(1).toFloat()

    private fun mapTouchY(rawY: Float): Float =
        rawY * session.viewportHeight.toFloat() / height.coerceAtLeast(1).toFloat()

    private fun applyScaledSafeInsets() {
        if (width <= 0 || height <= 0) return
        val scaleX = session.viewportWidth.toFloat() / width.toFloat()
        val scaleY = session.viewportHeight.toFloat() / height.toFloat()
        session.setSafeInsets(
            rawInsetsPx[0] * scaleX,
            rawInsetsPx[1] * scaleY,
            rawInsetsPx[2] * scaleX,
            rawInsetsPx[3] * scaleY,
        )
    }

    private fun findHostActivity(): Activity? {
        var ctx: Context? = context
        while (ctx is ContextWrapper) {
            if (ctx is Activity) return ctx
            ctx = ctx.baseContext
        }
        return null
    }

    /**
     * Automatically syncs Android status bar and navigation bar icon appearance (`Light` vs `Dark`)
     * whenever [IguanodonThemeMode] changes, eliminating the need for per-app `expect/actual` controllers.
     */
    fun syncSystemBarIconPolarity(darkTheme: Boolean) {
        val activity = findHostActivity() ?: return
        val window = activity.window ?: return
        val lightBars = !darkTheme
        if (Build.VERSION.SDK_INT >= 30) {
            val mask = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
                WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
            window.insetsController?.setSystemBarsAppearance(
                if (lightBars) mask else 0,
                mask,
            )
        } else {
            @Suppress("DEPRECATION")
            val decor = window.decorView
            @Suppress("DEPRECATION")
            var flags = decor.systemUiVisibility
            @Suppress("DEPRECATION")
            val mask = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR or View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR
            flags = if (lightBars) (flags or mask) else (flags and mask.inv())
            @Suppress("DEPRECATION")
            decor.systemUiVisibility = flags
        }
    }

    init {
        setBackgroundColor(Color.TRANSPARENT)
        runCatching { context.cacheDir?.absolutePath }
            .getOrNull()
            ?.takeIf { it.isNotBlank() }
            ?.let { session.setPipelineCacheDir(it) }
        if (interactiveFps >= 60) {
            session.setPowerMode(IguanodonPowerMode.Performance)
            session.setFrameRateLimit(IguanodonFrameRateLimit.Fps120)
        } else {
            session.setPowerMode(IguanodonPowerMode.PowerSaving)
        }
        if (translucentSurface) {
            backingSurfaceView.holder.setFormat(PixelFormat.TRANSLUCENT)
            session.setTransparentBackdrop(true)
        }

        backingSurfaceView.holder.addCallback(this)
        addView(
            backingSurfaceView,
            LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT),
        )

        compositionHost.setContent(content)

        snapshotWriteObserver = Snapshot.registerGlobalWriteObserver {
            if (!powerSuspended && running && windowVisible) {
                requestRenderFrame()
            }
        }
        // Keep Choreographer ticking gently during cold startup so an async Vulkan pipeline warm-up
        // lights up the desktop on the very next VSync even when 0-FPS idle sleep is enabled.
        interactiveUntilNanos = monoNanos() + 8_000_000_000L

        isFocusable = true
        isFocusableInTouchMode = true

        session.onThemeModeChanged = { mode ->
            post {
                syncSystemBarIconPolarity(darkTheme = (mode == IguanodonThemeMode.Dark))
            }
        }

        session.onTextInputFocusChanged = { focused ->
            post {
                if (focused) {
                    showSoftKeyboard()
                } else {
                    hideSoftKeyboard()
                }
            }
        }

        setOnApplyWindowInsetsListener { v, insets ->
            if (Build.VERSION.SDK_INT >= 30) {
                val mask = WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout()
                val sys = insets.getInsets(mask)
                val ime = insets.getInsets(WindowInsets.Type.ime())
                rawInsetsPx[0] = sys.left
                rawInsetsPx[1] = sys.top
                rawInsetsPx[2] = sys.right
                rawInsetsPx[3] = maxOf(sys.bottom, ime.bottom)
            } else {
                @Suppress("DEPRECATION")
                rawInsetsPx[0] = insets.systemWindowInsetLeft
                @Suppress("DEPRECATION")
                rawInsetsPx[1] = insets.systemWindowInsetTop
                @Suppress("DEPRECATION")
                rawInsetsPx[2] = insets.systemWindowInsetRight
                @Suppress("DEPRECATION")
                rawInsetsPx[3] = insets.systemWindowInsetBottom
            }
            applyScaledSafeInsets()
            boostInteractive(220L)
            v.onApplyWindowInsets(insets)
        }
    }

    @Composable
    fun BindSharedComposableContent() {
        CompositionLocalProvider(LocalIguanodonSession provides session) {
            content()
        }
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        syncSystemBarIconPolarity(darkTheme = (session.currentThemeMode == IguanodonThemeMode.Dark))
    }

    private fun computeLogicalViewport(rawWidthPx: Int, rawHeightPx: Int): Pair<Int, Int> {
        val safeW = rawWidthPx.coerceAtLeast(320).toDouble()
        val safeH = rawHeightPx.coerceAtLeast(240).toDouble()
        val density = resources.displayMetrics.density.coerceIn(1.0f, 4.0f).toDouble()
        val swDp = resources.configuration.smallestScreenWidthDp
        // Use real Android dp density (with a subtle 0.92x UI density factor so 16.5px glyphs read at a crisp ~15sp)
        // while strictly preserving 1:1 physical pixel aspect ratio across phones, foldables, tablets, & Chromebooks!
        val uiDivisor = if (swDp >= 600) (density * 0.94).coerceAtLeast(1.0) else (density * 0.88).coerceAtLeast(1.0)
        var scale = 1.0 / uiDivisor
        if (swDp < 600 && safeW < safeH && safeW * scale < 460.0) {
            scale = 460.0 / safeW
        }
        val maxPixels = 1_850_000.0
        val projected = (safeW * scale) * (safeH * scale)
        if (projected > maxPixels) {
            scale *= kotlin.math.sqrt(maxPixels / projected)
        }
        val w = (kotlin.math.round(safeW * scale).toInt() and -2).coerceIn(360, 2400)
        val h = (kotlin.math.round(safeH * scale).toInt() and -2).coerceIn(280, 2400)
        return w to h
    }

    private fun computeRenderBufferSize(
        rawWidthPx: Int,
        rawHeightPx: Int,
        logicalW: Int,
        logicalH: Int,
    ): Pair<Int, Int> {
        val scale = currentResolutionScale.coerceIn(0.35f, 1.0f).toDouble()
        if (scale >= 0.995) {
            return rawWidthPx.coerceIn(logicalW, 3840) to rawHeightPx.coerceIn(logicalH, 3840)
        }
        val rw = (kotlin.math.round(rawWidthPx.toDouble() * scale).toInt() and -2)
            .coerceIn(logicalW, 3840)
        val rh = (kotlin.math.round(rawHeightPx.toDouble() * scale).toInt() and -2)
            .coerceIn(logicalH, 3840)
        return rw to rh
    }

    private fun updateViewportAndBuffers(rawWidthPx: Int, rawHeightPx: Int): Boolean {
        if (rawWidthPx <= 0 || rawHeightPx <= 0) return false
        val (logicalW, logicalH) = computeLogicalViewport(rawWidthPx, rawHeightPx)
        val changed = session.viewportWidth != logicalW || session.viewportHeight != logicalH
        if (changed) {
            session.resize(logicalW, logicalH)
            boostInteractive(300L)
        }
        val (renderW, renderH) = computeRenderBufferSize(rawWidthPx, rawHeightPx, logicalW, logicalH)
        targetRenderW = renderW
        targetRenderH = renderH
        val isNativeSize = (renderW == rawWidthPx && renderH == rawHeightPx)
        if (isNativeSize) {
            if (appliedSurfaceW != 0 || appliedSurfaceH != 0) {
                appliedSurfaceW = 0
                appliedSurfaceH = 0
                backingSurfaceView.holder.setSizeFromLayout()
            }
        } else if (appliedSurfaceW != renderW || appliedSurfaceH != renderH) {
            appliedSurfaceW = renderW
            appliedSurfaceH = renderH
            backingSurfaceView.holder.setFixedSize(renderW, renderH)
        }
        applyScaledSafeInsets()
        return changed
    }

    private fun ensureBuffersMatchViewport() {
        val w = session.viewportWidth.coerceAtLeast(1)
        val h = session.viewportHeight.coerceAtLeast(1)
        val neededBytes = w * h * 4
        if (rgbaBytes.size != neededBytes) {
            rgbaBytes = ByteArray(neededBytes)
        }
        if (frameBitmap.width != w || frameBitmap.height != h) {
            frameBitmap = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        }
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        updateViewportAndBuffers(w, h)
    }

    override fun onWindowVisibilityChanged(visibility: Int) {
        super.onWindowVisibilityChanged(visibility)
        windowVisible = (visibility == View.VISIBLE)
        if (!windowVisible) {
            frameCallbackPosted = false
            Choreographer.getInstance().removeFrameCallback(this)
        } else if (running && !powerSuspended) {
            boostInteractive(250L)
        }
    }

    private fun attachSurfaceIfNeeded(surface: android.view.Surface?) {
        if (surface == null || !surface.isValid) return
        val w = targetRenderW.takeIf { it > 0 } ?: session.viewportWidth
        val h = targetRenderH.takeIf { it > 0 } ?: session.viewportHeight
        if (surface === attachedSurface &&
            w == attachedSurfaceW &&
            h == attachedSurfaceH &&
            isTranslucentBackdrop == attachedTranslucent &&
            session.hasVulkanSwapchain
        ) {
            return
        }
        session.attachAndroidSurface(
            surface = surface,
            width = w,
            height = h,
            updateLogicalViewport = false,
        )
        if (attachedSurface !== surface) {
            appliedSurfaceFrameRate = -1f
        }
        attachedSurface = surface
        attachedSurfaceW = w
        attachedSurfaceH = h
        attachedTranslucent = isTranslucentBackdrop
    }

    override fun surfaceCreated(holder: SurfaceHolder) {
        running = true
        lastFrameNanos = monoNanos()
        if (isTranslucentBackdrop) {
            session.setTransparentBackdrop(true)
            if (appliedHolderFormat != PixelFormat.TRANSLUCENT) {
                appliedHolderFormat = PixelFormat.TRANSLUCENT
                holder.setFormat(PixelFormat.TRANSLUCENT)
            }
        }
        val viewW = this.width.takeIf { it > 0 } ?: holder.surfaceFrame.width()
        val viewH = this.height.takeIf { it > 0 } ?: holder.surfaceFrame.height()
        if (viewW > 0 && viewH > 0) {
            updateViewportAndBuffers(viewW, viewH)
        }
        attachSurfaceIfNeeded(holder.surface)
        requestApplyInsets()
        syncSystemBarIconPolarity(darkTheme = (session.currentThemeMode == IguanodonThemeMode.Dark))
        if (!powerSuspended) {
            boostInteractive(350L)
        }
    }

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        // Always derive logical viewport from the parent View's physical screen pixels, not the scaled Surface buffer!
        val viewW = this.width.takeIf { it > 0 } ?: width
        val viewH = this.height.takeIf { it > 0 } ?: height
        updateViewportAndBuffers(viewW, viewH)
        attachSurfaceIfNeeded(holder.surface)
        if (!powerSuspended) {
            boostInteractive(250L)
        }
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        running = false
        isTouchDown = false
        touchDraggingOrIntercepted = false
        longPressTriggeredOnCurrentTouch = false
        removeCallbacks(longPressRunnable)
        frameCallbackPosted = false
        Choreographer.getInstance().removeFrameCallback(this)
        session.onPointerCancel()
        attachedSurface = null
        attachedSurfaceW = 0
        attachedSurfaceH = 0
        appliedSurfaceFrameRate = -1f
        session.attachAndroidSurface(null, 0, 0)
    }

    override fun doFrame(frameTimeNanos: Long) {
        frameCallbackPosted = false
        if (!running || !windowVisible || powerSuspended) return
        val nowMono = monoNanos()
        val isInteractiveNow = isTouchDown || nowMono < interactiveUntilNanos
        if (!isInteractiveNow && !needsImmediateFrame && currentAmbientFps <= 0) {
            // Strict Zero-FPS static idle mode: drop LTPO frame-rate vote to 0Hz and park completely!
            updateSurfaceFrameRateVote(0f)
            return
        }
        updateSurfaceFrameRateVote(
            if (isInteractiveNow) currentInteractiveFps.toFloat() else currentAmbientFps.toFloat(),
        )
        val elapsedNanos = frameTimeNanos - lastFrameNanos
        val adaptiveInterval = if (isInteractiveNow) {
            interactiveIntervalNanos
        } else {
            ambientIntervalNanos
        }
        val minIntervalNanos = maxOf(adaptiveInterval, session.targetFrameIntervalNanos)
        // Subtract a 2.8ms vsync/ARR phase-jitter tolerance (under half an 8.33ms 120Hz sub-tick) so
        // 60Hz/90Hz/120Hz Choreographer ticks on Android 15-17 ARR displays never skip an extra cycle.
        if (!needsImmediateFrame && minIntervalNanos in 1L until Long.MAX_VALUE && elapsedNanos in 1L until (minIntervalNanos - 2_800_000L)) {
            scheduleNextFrameIfNeeded()
            return
        }
        needsImmediateFrame = false
        val dt = if (lastFrameNanos == 0L) 0.016f else (elapsedNanos / 1_000_000_000.0f).coerceIn(1f / 1000f, 0.15f)
        lastFrameNanos = frameTimeNanos

        if (width > 0 && height > 0) {
            updateViewportAndBuffers(width, height)
            if (attachedSurface != null) {
                attachSurfaceIfNeeded(attachedSurface)
            }
        }

        compositionHost.doFrame(frameTimeNanos)

        if (session.hasVulkanSwapchain) {
            session.renderAndPresent(dt)
        } else {
            ensureBuffersMatchViewport()
            session.renderFrame(dt, rgbaBytes)

            val holder = backingSurfaceView.holder
            val canvas = holder.lockCanvas()
            if (canvas != null) {
                try {
                    if (isTranslucentBackdrop) {
                        canvas.drawColor(Color.TRANSPARENT, PorterDuff.Mode.CLEAR)
                    }
                    frameBitmap.copyPixelsFromBuffer(ByteBuffer.wrap(rgbaBytes))
                    val dstRect = Rect(0, 0, canvas.width, canvas.height)
                    canvas.drawBitmap(frameBitmap, null, dstRect, null)
                } finally {
                    holder.unlockCanvasAndPost(canvas)
                }
            }
        }

        if (isTouchDown || monoNanos() < interactiveUntilNanos || needsImmediateFrame || currentAmbientFps > 0) {
            scheduleNextFrameIfNeeded()
        } else {
            updateSurfaceFrameRateVote(0f)
        }
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        val x = mapTouchX(event.x)
        val y = mapTouchY(event.y)
        val action = event.actionMasked
        if (action == MotionEvent.ACTION_DOWN) {
            stopFling()
            velocityTracker?.recycle()
            velocityTracker = VelocityTracker.obtain()
            sliderAxisDecided = false
        }
        velocityTracker?.addMovement(event)
        val intercepted = onRawTouchListener?.invoke(event, x, y) == true
        if (intercepted) {
            // Immediately cancel any pending long-press timer and pressed node click!
            removeCallbacks(longPressRunnable)
            if (!touchDraggingOrIntercepted) {
                touchDraggingOrIntercepted = true
                session.onPointerCancel()
            }
            if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
                isTouchDown = false
                touchDraggingOrIntercepted = false
                longPressTriggeredOnCurrentTouch = false
                boostInteractive(360L)
            } else {
                isTouchDown = true
                boostInteractive(360L)
            }
            return true
        }

        when (action) {
            MotionEvent.ACTION_DOWN -> {
                isTouchDown = true
                touchDraggingOrIntercepted = false
                longPressTriggeredOnCurrentTouch = false
                touchDownLogicalX = x
                touchDownLogicalY = y
                prevTouchLogicalX = x
                prevTouchLogicalY = y
                boostInteractive(350L)
                requestFocus()
                removeCallbacks(longPressRunnable)
                postDelayed(longPressRunnable, longPressTimeoutMs)
                session.onPointerMove(x, y)
                session.onPointerDown(x, y, isRightClickOrLongPress = false)
                if (session.hasActiveSliderDrag) {
                    removeCallbacks(longPressRunnable)
                }
                return true
            }
            MotionEvent.ACTION_POINTER_DOWN -> {
                if (event.pointerCount >= 2) {
                    removeCallbacks(longPressRunnable)
                    if (!touchDraggingOrIntercepted) {
                        touchDraggingOrIntercepted = true
                        session.onPointerCancel()
                    }
                }
                return true
            }
            MotionEvent.ACTION_MOVE -> {
                boostInteractive(220L)
                if (session.hasActiveSliderDrag && !sliderAxisDecided) {
                    // Decide whether this gesture is a horizontal slider drag or a vertical scroll.
                    val adx = kotlin.math.abs(x - touchDownLogicalX)
                    val ady = kotlin.math.abs(y - touchDownLogicalY)
                    if (adx > touchSlopLogical * 0.6f || ady > touchSlopLogical * 0.6f) {
                        if (ady > adx) {
                            // Vertical intent: release the slider so the parent list scrolls instead.
                            removeCallbacks(longPressRunnable)
                            touchDraggingOrIntercepted = true
                            session.onPointerCancel()
                        } else {
                            sliderAxisDecided = true
                        }
                    }
                }
                if (session.hasActiveSliderDrag) {
                    removeCallbacks(longPressRunnable)
                    session.onPointerMove(x, y)
                    prevTouchLogicalX = x
                    prevTouchLogicalY = y
                    return true
                }
                val totalDx = x - touchDownLogicalX
                val totalDy = y - touchDownLogicalY
                val distFromDown = kotlin.math.hypot(totalDx.toDouble(), totalDy.toDouble()).toFloat()
                if (!touchDraggingOrIntercepted && distFromDown > touchSlopLogical) {
                    touchDraggingOrIntercepted = true
                    removeCallbacks(longPressRunnable)
                    session.onPointerCancel()
                }
                if (touchDraggingOrIntercepted && !longPressTriggeredOnCurrentTouch) {
                    val stepDx = prevTouchLogicalX - x
                    val stepDy = prevTouchLogicalY - y
                    if (kotlin.math.abs(stepDx) > 0.2f || kotlin.math.abs(stepDy) > 0.2f) {
                        session.onScroll2D(x, y, stepDx, stepDy)
                    }
                } else if (!longPressTriggeredOnCurrentTouch) {
                    session.onPointerMove(x, y)
                }
                prevTouchLogicalX = x
                prevTouchLogicalY = y
                return true
            }
            MotionEvent.ACTION_UP -> {
                removeCallbacks(longPressRunnable)
                isTouchDown = false
                boostInteractive(300L)
                val wasScrolling = touchDraggingOrIntercepted && !longPressTriggeredOnCurrentTouch &&
                    !session.hasActiveSliderDrag
                if (session.hasActiveSliderDrag || (!longPressTriggeredOnCurrentTouch && !touchDraggingOrIntercepted)) {
                    session.onPointerUp(x, y)
                } else {
                    session.onPointerCancel()
                }
                if (wasScrolling) startFlingFromTracker(x, y)
                velocityTracker?.recycle()
                velocityTracker = null
                touchDraggingOrIntercepted = false
                longPressTriggeredOnCurrentTouch = false
                return true
            }
            MotionEvent.ACTION_CANCEL -> {
                velocityTracker?.recycle()
                velocityTracker = null
                removeCallbacks(longPressRunnable)
                isTouchDown = false
                touchDraggingOrIntercepted = false
                longPressTriggeredOnCurrentTouch = false
                session.onPointerCancel()
                return true
            }
        }
        return super.onTouchEvent(event)
    }

    override fun onCheckIsTextEditor(): Boolean = true

    override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection {
        outAttrs.inputType = InputType.TYPE_CLASS_TEXT or
            InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD or
            InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        outAttrs.imeOptions = EditorInfo.IME_ACTION_SEARCH or
            EditorInfo.IME_FLAG_NO_EXTRACT_UI or
            EditorInfo.IME_FLAG_NO_FULLSCREEN
        imeComposingLength = 0

        return object : BaseInputConnection(this, false) {
            override fun setComposingText(text: CharSequence?, newCursorPosition: Int): Boolean {
                val raw = text?.toString().orEmpty()
                val prevComp = imeComposingLength
                imeComposingLength = raw.count { it.code in 32..126 }
                session.applyImeTextEdit(deleteBeforeCount = prevComp, insertText = raw)
                boostInteractive(300L)
                return true
            }

            override fun commitText(text: CharSequence?, newCursorPosition: Int): Boolean {
                val raw = text?.toString().orEmpty()
                val prevComp = imeComposingLength
                imeComposingLength = 0
                session.applyImeTextEdit(deleteBeforeCount = prevComp, insertText = raw)
                boostInteractive(300L)
                return true
            }

            override fun finishComposingText(): Boolean {
                imeComposingLength = 0
                return true
            }

            override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
                val del = beforeLength.coerceAtLeast(0)
                imeComposingLength = 0
                if (del > 0) {
                    session.applyImeTextEdit(deleteBeforeCount = del, insertText = "")
                    boostInteractive(300L)
                }
                return true
            }

            override fun performEditorAction(actionCode: Int): Boolean {
                imeComposingLength = 0
                hideSoftKeyboard()
                return true
            }

            override fun sendKeyEvent(event: KeyEvent): Boolean {
                if (event.action == KeyEvent.ACTION_DOWN) {
                    when (event.keyCode) {
                        KeyEvent.KEYCODE_DEL -> {
                            imeComposingLength = 0
                            session.applyImeTextEdit(deleteBeforeCount = 1, insertText = "")
                            boostInteractive(300L)
                            return true
                        }
                        KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> {
                            imeComposingLength = 0
                            hideSoftKeyboard()
                            return true
                        }
                    }
                    val unicode = event.unicodeChar
                    if (unicode in 32..126) {
                        imeComposingLength = 0
                        session.applyImeTextEdit(deleteBeforeCount = 0, insertText = unicode.toChar().toString())
                        boostInteractive(300L)
                        return true
                    }
                }
                return super.sendKeyEvent(event)
            }
        }
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        if (keyCode == KeyEvent.KEYCODE_DEL) {
            imeComposingLength = 0
            boostInteractive(250L)
            if (!session.applyImeTextEdit(deleteBeforeCount = 1, insertText = "")) {
                session.onBackspace()
            }
            return true
        }
        if (keyCode == KeyEvent.KEYCODE_ENTER || keyCode == KeyEvent.KEYCODE_NUMPAD_ENTER) {
            imeComposingLength = 0
            hideSoftKeyboard()
            return true
        }
        val unicode = event.unicodeChar
        if (unicode in 32..126) {
            imeComposingLength = 0
            boostInteractive(250L)
            if (!session.applyImeTextEdit(deleteBeforeCount = 0, insertText = unicode.toChar().toString())) {
                session.onKeyChar(unicode.toChar())
            }
            return true
        }
        return super.onKeyDown(keyCode, event)
    }

    fun releaseEngine() {
        running = false
        removeCallbacks(longPressRunnable)
        frameCallbackPosted = false
        Choreographer.getInstance().removeFrameCallback(this)
        snapshotWriteObserver?.dispose()
        snapshotWriteObserver = null
        compositionHost.dispose()
        session.close()
    }
}
