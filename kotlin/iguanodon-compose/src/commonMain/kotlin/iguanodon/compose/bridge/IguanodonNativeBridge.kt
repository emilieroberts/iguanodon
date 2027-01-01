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

package iguanodon.compose.bridge

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import iguanodon.compose.ByteBufferCommandEncoder
import iguanodon.compose.IguanodonEventMask
import iguanodon.compose.IguanodonFrameRateLimit
import iguanodon.compose.IguanodonModifier
import iguanodon.compose.IguanodonNode
import iguanodon.compose.IguanodonPowerMode
import iguanodon.compose.IguanodonRendererBackend
import iguanodon.compose.IguanodonThemeMode
import iguanodon.compose.ReverseEventTypes

/**
 * Multiplatform native/WebAssembly bridge to `iguanodon_ffi`:
 * - **Android / Linux / Windows / macOS**: JNI (`libiguanodon_ffi.so`, `iguanodon_ffi.dll`, `libiguanodon_ffi.dylib`)
 * - **Web (`jsMain`)**: WebAssembly (`iguanodon_ffi.wasm`)
 * - **iOS (`iosMain`)**: Static C-ABI (`libiguanodon_ffi.a`)
 */
expect object IguanodonNativeBridge {
    val isNativeLoaded: Boolean

    fun createEngine(width: Float, height: Float): Long
    fun destroyEngine(handle: Long)
    fun resizeEngine(handle: Long, width: Float, height: Float)
    fun setSafeInsets(handle: Long, left: Float, top: Float, right: Float, bottom: Float)
    fun flushCommands(handle: Long, batch: ByteArray): Int
    fun pollEvents(handle: Long, outBuffer: ByteArray): Int
    fun pointerMove(handle: Long, x: Float, y: Float)
    fun pointerDown(handle: Long, x: Float, y: Float, isRightOrLongPress: Byte)
    fun pointerUp(handle: Long, x: Float, y: Float)
    fun pointerCancel(handle: Long)
    fun scroll(handle: Long, x: Float, y: Float, deltaY: Float)
    fun scroll2D(handle: Long, x: Float, y: Float, deltaX: Float, deltaY: Float)
    fun keyChar(handle: Long, codepoint: Int)
    fun backspace(handle: Long)
    fun setAndroidSurface(handle: Long, surface: Any?, width: Int, height: Int): Boolean
    fun renderAndPresent(handle: Long, dtSec: Float, width: Int, height: Int): Float
    fun waitIdle(handle: Long)
    fun renderFrameByteArray(
        handle: Long,
        dtSec: Float,
        width: Int,
        height: Int,
        outRgba: ByteArray,
    ): Float
}

/**
 * Platform-agnostic session controller shared across Android, Desktop, iOS, and WebAssembly.
 */
class IguanodonSession(
    initialWidth: Float = 1180f,
    initialHeight: Float = 760f,
) : AutoCloseable {
    var nativeHandle: Long = if (IguanodonNativeBridge.isNativeLoaded) {
        IguanodonNativeBridge.createEngine(initialWidth, initialHeight)
    } else {
        0L
    }
        private set

    val encoder = ByteBufferCommandEncoder()
    private val nodeRegistry = HashMap<Long, IguanodonNode>()
    private val eventPollBuffer = ByteArray(ReverseEventTypes.RECORD_BYTE_SIZE * 64)
    private var nextDynamicNodeId: Long = 1000L

    var viewportWidth: Int by mutableStateOf(initialWidth.toInt())
        private set
    var viewportHeight: Int by mutableStateOf(initialHeight.toInt())
        private set
    var safeInsetLeftDp: Float by mutableStateOf(0f)
        private set
    var safeInsetTopDp: Float by mutableStateOf(0f)
        private set
    var safeInsetRightDp: Float by mutableStateOf(0f)
        private set
    var safeInsetBottomDp: Float by mutableStateOf(0f)
        private set
    var latestFrameMs: Float = 0f
        private set
    var currentThemeMode: IguanodonThemeMode = IguanodonThemeMode.Dark
        private set
    var powerMode: IguanodonPowerMode = IguanodonPowerMode.Performance
        private set
    var frameRateLimit: IguanodonFrameRateLimit = IguanodonFrameRateLimit.Fps120
        private set
    var rendererBackend: IguanodonRendererBackend = IguanodonRendererBackend.Iguanodon
        private set
    var onThemeModeChanged: ((IguanodonThemeMode) -> Unit)? = null
    var onPowerModeChanged: ((IguanodonPowerMode) -> Unit)? = null
    var onFrameRateLimitChanged: ((IguanodonFrameRateLimit) -> Unit)? = null
    var onRendererBackendChanged: ((IguanodonRendererBackend) -> Unit)? = null
    var onTextInputFocusChanged: ((focused: Boolean) -> Unit)? = null
    var focusedTextFieldNodeId: Long = 0L
        private set

    fun focusTextField(nodeId: Long) {
        val node = nodeRegistry[nodeId] ?: return
        if (node.onTextChange != null) {
            focusedTextFieldNodeId = nodeId
            onTextInputFocusChanged?.invoke(true)
        }
    }

    fun clearTextFieldFocus() {
        if (focusedTextFieldNodeId != 0L) {
            focusedTextFieldNodeId = 0L
            onTextInputFocusChanged?.invoke(false)
        }
    }

    fun resolveActiveTextFieldNode(preferredId: Long = 0L): IguanodonNode? {
        if (preferredId != 0L) {
            nodeRegistry[preferredId]?.takeIf { it.onTextChange != null }?.let { return it }
        }
        if (focusedTextFieldNodeId != 0L) {
            nodeRegistry[focusedTextFieldNodeId]?.takeIf { it.onTextChange != null }?.let { return it }
        }
        return nodeRegistry.values.lastOrNull { it.onTextChange != null }
    }

    /**
     * Applies an Android IME (`InputConnection.commitText` / `setComposingText` / `deleteSurroundingText`)
     * edit directly to the active [IguanodonNode] `TextField` at 120Hz.
     */
    fun applyImeTextEdit(deleteBeforeCount: Int, insertText: String): Boolean {
        val node = resolveActiveTextFieldNode() ?: return false
        focusedTextFieldNodeId = node.nodeId
        var cur = node.textValue
        if (deleteBeforeCount > 0 && cur.isNotEmpty()) {
            cur = cur.dropLast(deleteBeforeCount.coerceAtMost(cur.length))
        }
        if (insertText.isNotEmpty()) {
            val clean = buildString(insertText.length) {
                for (ch in insertText) {
                    if (ch.code in 32..126) append(ch)
                }
            }
            cur += clean
        }
        if (cur != node.textValue) {
            node.textValue = cur
            node.onTextChange?.invoke(cur)
        }
        return true
    }

    val isPortrait: Boolean
        get() = viewportWidth < viewportHeight

    val effectiveFrameRateLimit: IguanodonFrameRateLimit
        get() = frameRateLimit.effectiveForPowerMode(powerMode)

    val targetFps: Int
        get() = effectiveFrameRateLimit.targetFps

    val targetFrameIntervalMs: Int
        get() = effectiveFrameRateLimit.frameIntervalMs.toInt()

    val targetFrameIntervalNanos: Long
        get() = effectiveFrameRateLimit.frameIntervalNanos

    fun allocateNodeId(): Long = nextDynamicNodeId++

    fun registerNode(node: IguanodonNode) {
        nodeRegistry[node.nodeId] = node
    }

    fun unregisterSubtree(node: IguanodonNode) {
        nodeRegistry.remove(node.nodeId)
        if (focusedTextFieldNodeId == node.nodeId) {
            focusedTextFieldNodeId = 0L
            onTextInputFocusChanged?.invoke(false)
        }
        for (c in node.children) {
            unregisterSubtree(c)
        }
    }

    fun syncModifierToNode(
        node: IguanodonNode,
        modifier: IguanodonModifier,
        flexDir: Byte = 0,
        align: Byte = 0,
        justify: Byte = 0,
        gapDp: Float = 0f,
    ) {
        node.modifierChain = modifier
        node.onClick = modifier.onClick
        node.onLongClick = modifier.onLongClick
        node.onHoverChanged = modifier.onHoverChanged
        node.onDragDelta = modifier.onDragDelta
        node.onNormalizedDrag = modifier.onNormalizedDrag
        node.onScrollDelta = modifier.onScrollDelta

        val effectiveHeightDp = if (modifier.heightDp > 0f) modifier.heightDp else modifier.minHeightDp
        encoder.encodeSetLayoutStyle(
            nodeId = node.nodeId,
            flexDir = flexDir,
            align = align,
            justify = justify,
            padL = modifier.padLeftDp,
            padT = modifier.padTopDp,
            padR = modifier.padRightDp,
            padB = modifier.padBottomDp,
            gap = gapDp,
            width = modifier.widthDp,
            height = effectiveHeightDp,
            minW = modifier.minWidthDp,
            maxW = modifier.maxWidthDp,
            weight = modifier.weight,
        )

        val hasVisual = modifier.bgRgba != 0 ||
            modifier.borderRgba != 0 ||
            modifier.borderW > 0f ||
            modifier.cornerRadiusDp > 0f ||
            modifier.clip
        if (hasVisual || node.hadVisualStyle) {
            node.hadVisualStyle = hasVisual
            encoder.encodeSetVisualStyle(
                nodeId = node.nodeId,
                bgRgba = modifier.bgRgba,
                borderRgba = modifier.borderRgba,
                borderW = modifier.borderW,
                cornerRadius = modifier.cornerRadiusDp,
                clip = if (modifier.clip) 1 else 0,
            )
        }

        val hasShader = modifier.shaderId != 0.toByte() || modifier.shaderP0 != 0f || modifier.shaderP1 != 0f || modifier.shaderP2 != 0f || modifier.shaderP3 != 0f
        if (hasShader || node.hadShaderEffect) {
            node.hadShaderEffect = hasShader
            encoder.encodeSetShaderEffect(
                nodeId = node.nodeId,
                shaderId = modifier.shaderId,
                p0 = modifier.shaderP0,
                p1 = modifier.shaderP1,
                p2 = modifier.shaderP2,
                p3 = modifier.shaderP3,
            )
        }

        val hasTransform = modifier.offsetXDp != 0f ||
            modifier.offsetYDp != 0f ||
            modifier.scaleX != 1f ||
            modifier.scaleY != 1f ||
            modifier.alpha != 1f ||
            modifier.rotationYRad != 0f ||
            modifier.rotationZRad != 0f
        if (hasTransform || node.hadTransform) {
            node.hadTransform = hasTransform
            encoder.encodeSetNodeTransform(
                nodeId = node.nodeId,
                offsetX = modifier.offsetXDp,
                offsetY = modifier.offsetYDp,
                scaleX = modifier.scaleX,
                scaleY = modifier.scaleY,
                opacity = modifier.alpha,
                rotYRad = modifier.rotationYRad,
                rotZRad = modifier.rotationZRad,
            )
        }

        if (modifier.scrollState != null) {
            encoder.encodeSetScrollState(
                nodeId = node.nodeId,
                axis = modifier.scrollAxis,
                offsetPx = modifier.scrollOffsetPx.toFloat(),
            )
        }

        var mask = 0
        if (node.onClick != null) mask = mask or IguanodonEventMask.CLICK
        if (node.onLongClick != null) mask = mask or IguanodonEventMask.LONG_CLICK
        if (node.onHoverChanged != null) mask = mask or IguanodonEventMask.HOVER
        if (node.onDragDelta != null || node.onNormalizedDrag != null) mask = mask or IguanodonEventMask.DRAG
        if (node.onTextChange != null) mask = mask or IguanodonEventMask.TEXT_INPUT or IguanodonEventMask.KEY
        if (modifier.scrollState != null || node.onScrollDelta != null) mask = mask or IguanodonEventMask.SCROLL
        if (mask != 0 || node.hadEventMask) {
            node.hadEventMask = (mask != 0)
            encoder.encodeSetEventMask(node.nodeId, mask)
        }
    }

    var transparentBackdrop: Boolean = false
        private set

    fun setTransparentBackdrop(transparent: Boolean) {
        transparentBackdrop = transparent
        encoder.encodeSetBackdropMode(transparent)
        flushPendingCommands()
    }

    fun setPipelineCacheDir(path: String) {
        if (path.isBlank()) return
        encoder.encodeSetPipelineCacheDir(path)
        flushPendingCommands()
    }

    fun waitGpuIdle() {
        if (nativeHandle != 0L) {
            IguanodonNativeBridge.waitIdle(nativeHandle)
        }
    }

    fun notifyThemeModeChanged(mode: IguanodonThemeMode) {
        if (currentThemeMode != mode) {
            currentThemeMode = mode
        }
        onThemeModeChanged?.invoke(mode)
    }

    fun setPowerMode(mode: IguanodonPowerMode) {
        powerMode = mode
        encoder.encodeSetPowerMode(mode)
        flushPendingCommands()
        onPowerModeChanged?.invoke(mode)
    }

    fun togglePowerMode(): IguanodonPowerMode {
        val next = powerMode.toggle()
        setPowerMode(next)
        return next
    }

    fun setFrameRateLimit(limit: IguanodonFrameRateLimit) {
        frameRateLimit = limit
        encoder.encodeSetFrameRateLimit(limit)
        flushPendingCommands()
        onFrameRateLimitChanged?.invoke(limit)
    }

    fun setRendererBackend(backend: IguanodonRendererBackend) {
        rendererBackend = backend
        encoder.encodeSetRendererBackend(backend)
        flushPendingCommands()
        onRendererBackendChanged?.invoke(backend)
    }

    fun toggleRendererBackend(): IguanodonRendererBackend {
        val next = rendererBackend.toggle()
        setRendererBackend(next)
        return next
    }

    fun resize(width: Int, height: Int) {
        val clampedW = width.coerceIn(240, 3840)
        val clampedH = height.coerceIn(240, 3840)
        if (clampedW != viewportWidth || clampedH != viewportHeight) {
            viewportWidth = clampedW
            viewportHeight = clampedH
            if (nativeHandle != 0L) {
                IguanodonNativeBridge.resizeEngine(
                    nativeHandle,
                    clampedW.toFloat(),
                    clampedH.toFloat(),
                )
            }
        }
    }

    fun setSafeInsets(left: Float, top: Float, right: Float, bottom: Float) {
        safeInsetLeftDp = left
        safeInsetTopDp = top
        safeInsetRightDp = right
        safeInsetBottomDp = bottom
        if (nativeHandle != 0L) {
            IguanodonNativeBridge.setSafeInsets(nativeHandle, left, top, right, bottom)
        }
    }

    fun flushByteArray(batch: ByteArray): Int {
        if (nativeHandle == 0L || batch.isEmpty()) return 0
        return IguanodonNativeBridge.flushCommands(nativeHandle, batch)
    }

    fun flushPendingCommands(): Int {
        if (encoder.isEmpty()) return 0
        val batch = encoder.toByteArrayAndClear()
        return flushByteArray(batch)
    }

    fun pollEvents(): Int {
        if (nativeHandle == 0L) return 0
        val bytesRead = IguanodonNativeBridge.pollEvents(nativeHandle, eventPollBuffer)
        if (bytesRead <= 0) return 0
        var count = 0
        var offset = 0
        while (offset + ReverseEventTypes.RECORD_BYTE_SIZE <= bytesRead &&
            offset + ReverseEventTypes.RECORD_BYTE_SIZE <= eventPollBuffer.size
        ) {
            val evType = eventPollBuffer[offset].toInt() and 0xFF
            val flags = eventPollBuffer[offset + 1].toInt() and 0xFF
            val auxU32 = readIntLe(eventPollBuffer, offset + 4)
            val nodeId = readLongLe(eventPollBuffer, offset + 8)
            val f0 = Float.fromBits(readIntLe(eventPollBuffer, offset + 16))
            val f1 = Float.fromBits(readIntLe(eventPollBuffer, offset + 20))
            val f2 = Float.fromBits(readIntLe(eventPollBuffer, offset + 24))
            val f3 = Float.fromBits(readIntLe(eventPollBuffer, offset + 28))

            when (evType) {
                ReverseEventTypes.CLICK -> {
                    val node = nodeRegistry[nodeId]
                    if (node?.onTextChange != null) {
                        focusTextField(nodeId)
                    }
                    node?.onClick?.invoke()
                }
                ReverseEventTypes.LONG_OR_SECONDARY_CLICK -> {
                    nodeRegistry[nodeId]?.onLongClick?.invoke()
                }
                ReverseEventTypes.HOVER_ENTER -> nodeRegistry[nodeId]?.onHoverChanged?.invoke(true)
                ReverseEventTypes.HOVER_EXIT -> nodeRegistry[nodeId]?.onHoverChanged?.invoke(false)
                ReverseEventTypes.DRAG_DELTA -> {
                    val node = nodeRegistry[nodeId]
                    if (flags == 0) {
                        node?.onDragDelta?.invoke(f0, f1)
                    }
                    if (node?.onNormalizedDrag != null) {
                        hasActiveSliderDrag = true
                        node.onNormalizedDrag?.invoke(flags != 0, f2, f3)
                    }
                }
                ReverseEventTypes.SCROLL_DELTA -> {
                    val node = nodeRegistry[nodeId]
                    node?.onScrollDelta?.invoke(f0, f1)
                    val st = node?.modifierChain?.scrollState
                    if (st != null) {
                        st.maxValue = kotlin.math.ceil(f0).toInt().coerceAtLeast(0)
                        st.dispatchRawDelta(f1)
                    }
                }
                ReverseEventTypes.KEY_CHAR -> {
                    val node = resolveActiveTextFieldNode(nodeId)
                    if (node?.onTextChange != null && auxU32 in 32..126) {
                        focusedTextFieldNodeId = node.nodeId
                        val next = node.textValue + auxU32.toChar()
                        node.textValue = next
                        node.onTextChange?.invoke(next)
                    }
                }
                ReverseEventTypes.KEY_BACKSPACE -> {
                    val node = resolveActiveTextFieldNode(nodeId)
                    if (node?.onTextChange != null && node.textValue.isNotEmpty()) {
                        focusedTextFieldNodeId = node.nodeId
                        val next = node.textValue.dropLast(1)
                        node.textValue = next
                        node.onTextChange?.invoke(next)
                    }
                }
                ReverseEventTypes.SAFE_INSETS -> {
                    safeInsetLeftDp = f0
                    safeInsetTopDp = f1
                    safeInsetRightDp = f2
                    safeInsetBottomDp = f3
                }
                ReverseEventTypes.THEME_MODE_CHANGED -> {
                    val nextMode = if (auxU32 == 1) IguanodonThemeMode.Light else IguanodonThemeMode.Dark
                    notifyThemeModeChanged(nextMode)
                }
                ReverseEventTypes.POWER_MODE_CHANGED -> {
                    val nextPwr = if (auxU32 == 1) IguanodonPowerMode.PowerSaving else IguanodonPowerMode.Performance
                    powerMode = nextPwr
                    onPowerModeChanged?.invoke(nextPwr)
                }
                ReverseEventTypes.RENDERER_BACKEND_CHANGED -> {
                    val nextBackend = if (auxU32 == 1) IguanodonRendererBackend.ComposeUi else IguanodonRendererBackend.Iguanodon
                    rendererBackend = nextBackend
                    onRendererBackendChanged?.invoke(nextBackend)
                }
                ReverseEventTypes.FRAME_RATE_LIMIT_CHANGED -> {
                    val nextLimit = IguanodonFrameRateLimit.fromCode(auxU32)
                    frameRateLimit = nextLimit
                    onFrameRateLimitChanged?.invoke(nextLimit)
                }
            }
            offset += ReverseEventTypes.RECORD_BYTE_SIZE
            count++
        }
        return count
    }

    fun tickEngine(dtSeconds: Float = 1f / 120f): Float {
        flushPendingCommands()
        pollEvents()
        return latestFrameMs
    }

    var hasActiveSliderDrag: Boolean = false
        private set

    fun onPointerMove(x: Float, y: Float) {
        if (nativeHandle != 0L) {
            IguanodonNativeBridge.pointerMove(nativeHandle, x, y)
            pollEvents()
        }
    }

    fun onPointerDown(x: Float, y: Float, isRightClickOrLongPress: Boolean = false) {
        hasActiveSliderDrag = false
        if (nativeHandle != 0L) {
            IguanodonNativeBridge.pointerDown(
                nativeHandle,
                x,
                y,
                if (isRightClickOrLongPress) 1 else 0,
            )
            pollEvents()
        }
    }

    fun onPointerUp(x: Float, y: Float) {
        hasActiveSliderDrag = false
        if (nativeHandle != 0L) {
            IguanodonNativeBridge.pointerUp(nativeHandle, x, y)
            pollEvents()
        }
    }

    fun onPointerCancel() {
        hasActiveSliderDrag = false
        if (nativeHandle != 0L) {
            IguanodonNativeBridge.pointerCancel(nativeHandle)
            pollEvents()
        }
    }

    fun onScroll(x: Float, y: Float, deltaY: Float) {
        if (nativeHandle != 0L) {
            IguanodonNativeBridge.scroll(nativeHandle, x, y, deltaY)
            pollEvents()
        }
    }

    fun onScroll2D(x: Float, y: Float, deltaX: Float, deltaY: Float) {
        if (nativeHandle != 0L) {
            IguanodonNativeBridge.scroll2D(nativeHandle, x, y, deltaX, deltaY)
            pollEvents()
        }
    }

    fun onKeyChar(ch: Char) {
        if (nativeHandle != 0L) {
            IguanodonNativeBridge.keyChar(nativeHandle, ch.code)
            pollEvents()
        }
    }

    fun onBackspace() {
        if (nativeHandle != 0L) {
            IguanodonNativeBridge.backspace(nativeHandle)
            pollEvents()
        }
    }

    var hasVulkanSwapchain: Boolean = false
        private set

    fun attachAndroidSurface(
        surface: Any?,
        width: Int,
        height: Int,
        updateLogicalViewport: Boolean = true,
    ): Boolean {
        if (nativeHandle == 0L) {
            hasVulkanSwapchain = false
            return false
        }
        val clampedW = width.coerceIn(0, 3840)
        val clampedH = height.coerceIn(0, 3840)
        if (updateLogicalViewport && surface != null && clampedW >= 240 && clampedH >= 240) {
            viewportWidth = clampedW
            viewportHeight = clampedH
        }
        hasVulkanSwapchain = IguanodonNativeBridge.setAndroidSurface(
            nativeHandle,
            surface,
            clampedW,
            clampedH,
        )
        return hasVulkanSwapchain
    }

    fun renderAndPresent(dtSeconds: Float): Float {
        flushPendingCommands()
        pollEvents()
        if (nativeHandle == 0L) return 0f
        latestFrameMs = IguanodonNativeBridge.renderAndPresent(
            nativeHandle,
            dtSeconds,
            viewportWidth,
            viewportHeight,
        )
        return latestFrameMs
    }

    fun renderFrame(dtSeconds: Float, outRgba: ByteArray): Float {
        flushPendingCommands()
        pollEvents()
        if (nativeHandle == 0L) return 0f
        latestFrameMs = IguanodonNativeBridge.renderFrameByteArray(
            nativeHandle,
            dtSeconds,
            viewportWidth,
            viewportHeight,
            outRgba,
        )
        return latestFrameMs
    }

    override fun close() {
        if (nativeHandle != 0L) {
            IguanodonNativeBridge.destroyEngine(nativeHandle)
            nativeHandle = 0L
        }
    }

    private fun readIntLe(buf: ByteArray, offset: Int): Int {
        return (buf[offset].toInt() and 0xFF) or
            ((buf[offset + 1].toInt() and 0xFF) shl 8) or
            ((buf[offset + 2].toInt() and 0xFF) shl 16) or
            ((buf[offset + 3].toInt() and 0xFF) shl 24)
    }

    private fun readLongLe(buf: ByteArray, offset: Int): Long {
        val lo = readIntLe(buf, offset).toLong() and 0xFFFFFFFFL
        val hi = readIntLe(buf, offset + 4).toLong() and 0xFFFFFFFFL
        return lo or (hi shl 32)
    }
}
