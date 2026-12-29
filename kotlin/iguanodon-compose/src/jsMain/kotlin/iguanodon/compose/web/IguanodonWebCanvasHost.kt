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

package iguanodon.compose.web

import androidx.compose.runtime.Composable
import androidx.compose.runtime.snapshots.ObserverHandle
import androidx.compose.runtime.snapshots.Snapshot
import iguanodon.compose.IguanodonCompositionHost
import iguanodon.compose.bridge.IguanodonNativeBridge
import iguanodon.compose.bridge.IguanodonSession
import kotlinx.browser.document
import kotlinx.browser.window
import kotlinx.coroutines.Dispatchers
import org.khronos.webgl.Float32Array
import org.khronos.webgl.Uint8Array
import org.khronos.webgl.Uint8ClampedArray
import org.w3c.dom.CanvasRenderingContext2D
import org.w3c.dom.HTMLCanvasElement
import org.w3c.dom.ImageData
import org.w3c.dom.events.KeyboardEvent
import org.w3c.dom.events.MouseEvent
import org.w3c.dom.events.WheelEvent
import kotlin.math.min
import kotlin.math.round
import kotlin.math.sqrt

/**
 * Hardware-accelerated WebGL 2.0 (`#version 300 es`) + HiDPI (`devicePixelRatio`) HTML5 `<canvas>` host
 * for Iguanodon (`iguanodon_ffi.wasm`), with automatic graceful fallback to 2D Canvas `ImageData`.
 */
class IguanodonWebCanvasHost(
    canvasElementId: String = "iguanodon-canvas",
    ambientFps: Int = 12,
    interactiveFps: Int = 60,
    private val content: @Composable () -> Unit,
) {
    companion object {
        fun isWebGl2Supported(): Boolean {
            return try {
                val probe = document.createElement("canvas") as HTMLCanvasElement
                val gl = probe.getContext("webgl2")
                gl != null
            } catch (_: Throwable) {
                false
            }
        }
    }

    private data class ViewportMetrics(
        val physicalW: Int,
        val physicalH: Int,
        val logicalW: Int,
        val logicalH: Int,
    )

    var canvas: HTMLCanvasElement
        private set
    val isHardwareGpuActive: Boolean
    private val webglBackend: WebGl2GpuRenderer?
    private val ctx2d: CanvasRenderingContext2D?

    val session: IguanodonSession
    val compositionHost: IguanodonCompositionHost

    private val ambientIntervalMs: Double
    private val interactiveIntervalMs: Double

    private var lastFrameMs: Double = 0.0
    private var interactiveUntilMs: Double = window.performance.now() + 320.0
    private var isPointerDown: Boolean = false
    private var lastTouchX: Float = 0f
    private var lastTouchY: Float = 0f
    private var needsImmediateFrame: Boolean = true
    private var inDoFrame: Boolean = false
    private var snapshotObserver: ObserverHandle? = null
    private var disposed: Boolean = false

    init {
        var targetCanvas = (document.getElementById(canvasElementId) as? HTMLCanvasElement)
            ?: error("Missing <canvas id=\"$canvasElementId\">")

        val prelimMetrics = computeViewportMetrics(window.innerWidth, window.innerHeight, true)
        session = IguanodonSession(
            initialWidth = prelimMetrics.logicalW.toFloat(),
            initialHeight = prelimMetrics.logicalH.toFloat(),
        )

        var gpu: WebGl2GpuRenderer? = null
        var rawGl: dynamic = null
        try {
            val attrs = js(
                "({ alpha: false, antialias: false, depth: false, stencil: false, " +
                    "premultipliedAlpha: false, preserveDrawingBuffer: true, powerPreference: 'high-performance' })",
            )
            rawGl = targetCanvas.getContext("webgl2", attrs)
            if (rawGl != null && rawGl != undefined) {
                gpu = WebGl2GpuRenderer.tryCreate(rawGl, session.nativeHandle)
            }
        } catch (t: Throwable) {
            console.warn("[IguanodonWeb] WebGL2 init threw, falling back to Canvas2D:", t)
        }

        if (gpu != null) {
            canvas = targetCanvas
            webglBackend = gpu
            ctx2d = null
            isHardwareGpuActive = true
        } else {
            if (rawGl != null && rawGl != undefined) {
                val fresh = targetCanvas.cloneNode(false) as HTMLCanvasElement
                targetCanvas.parentNode?.replaceChild(fresh, targetCanvas)
                targetCanvas = fresh
            }
            canvas = targetCanvas
            webglBackend = null
            ctx2d = canvas.getContext("2d") as CanvasRenderingContext2D
            isHardwareGpuActive = false
        }

        val effAmbient = if (isHardwareGpuActive) ambientFps.coerceIn(1, 60) else min(ambientFps, 10).coerceAtLeast(1)
        val effInteractive = if (isHardwareGpuActive) interactiveFps.coerceIn(15, 120) else min(interactiveFps, 25).coerceAtLeast(10)
        ambientIntervalMs = 1000.0 / effAmbient.toDouble()
        interactiveIntervalMs = 1000.0 / effInteractive.toDouble()

        val initMetrics = computeViewportMetrics(window.innerWidth, window.innerHeight, isHardwareGpuActive)
        canvas.width = initMetrics.physicalW
        canvas.height = initMetrics.physicalH
        if (initMetrics.logicalW != session.viewportWidth || initMetrics.logicalH != session.viewportHeight) {
            session.resize(initMetrics.logicalW, initMetrics.logicalH)
        }

        compositionHost = IguanodonCompositionHost(session = session, parentContext = Dispatchers.Unconfined)
        compositionHost.setContent(content)

        snapshotObserver = Snapshot.registerGlobalWriteObserver {
            if (!disposed && !inDoFrame) {
                needsImmediateFrame = true
            }
        }

        installDomListeners()
        scheduleNextFrame()
    }

    private fun currentDevicePixelRatio(): Double {
        val raw = window.devicePixelRatio
        return if (raw.isFinite() && raw > 0.0) raw.coerceIn(1.0, 3.0) else 1.0
    }

    private fun computeViewportMetrics(winW: Int, winH: Int, gpuActive: Boolean): ViewportMetrics {
        val safeCssW = winW.coerceAtLeast(320).toDouble()
        val safeCssH = winH.coerceAtLeast(240).toDouble()

        if (!gpuActive) {
            var scale = 1.0
            val maxPixels = 2_200_000.0
            val projected = safeCssW * safeCssH
            if (projected > maxPixels) {
                scale = sqrt(maxPixels / projected)
            }
            val w = round(safeCssW * scale).toInt().coerceIn(320, 2560)
            val h = round(safeCssH * scale).toInt().coerceIn(240, 1600)
            return ViewportMetrics(physicalW = w, physicalH = h, logicalW = w, logicalH = h)
        }

        val dpr = currentDevicePixelRatio()
        val physW = round(safeCssW * dpr).toInt().coerceIn(320, 7680)
        val physH = round(safeCssH * dpr).toInt().coerceIn(240, 4320)

        val uiScale = if (dpr > 1.05) {
            dpr
        } else if (physW >= 2400 && physH >= 1300) {
            min(physW.toDouble() / 1680.0, physH.toDouble() / 945.0).coerceIn(1.0, 2.75)
        } else {
            1.0
        }
        val logW = round(physW.toDouble() / uiScale).toInt().coerceAtLeast(320)
        val logH = round(physH.toDouble() / uiScale).toInt().coerceAtLeast(240)
        return ViewportMetrics(
            physicalW = physW,
            physicalH = physH,
            logicalW = logW,
            logicalH = logH,
        )
    }

    private fun syncViewportIfChanged(): Boolean {
        val m = computeViewportMetrics(window.innerWidth, window.innerHeight, isHardwareGpuActive)
        var changed = false
        if (canvas.width != m.physicalW || canvas.height != m.physicalH) {
            canvas.width = m.physicalW
            canvas.height = m.physicalH
            changed = true
        }
        if (m.logicalW != session.viewportWidth || m.logicalH != session.viewportHeight) {
            session.resize(m.logicalW, m.logicalH)
            changed = true
        }
        return changed
    }

    private fun mapClientCoords(clientX: Double, clientY: Double): Pair<Float, Float> {
        val rect = canvas.getBoundingClientRect()
        val rw = rect.width.coerceAtLeast(1.0)
        val rh = rect.height.coerceAtLeast(1.0)
        val x = ((clientX - rect.left) / rw * session.viewportWidth).toFloat()
        val y = ((clientY - rect.top) / rh * session.viewportHeight).toFloat()
        return x to y
    }

    private fun boostInteractive(durationMs: Double = 250.0) {
        interactiveUntilMs = window.performance.now() + durationMs
        needsImmediateFrame = true
    }

    private fun installDomListeners() {
        window.addEventListener("resize", {
            if (syncViewportIfChanged()) {
                boostInteractive(300.0)
            }
        })

        document.addEventListener("visibilitychange", {
            if (document.asDynamic().hidden != true) {
                boostInteractive(180.0)
            }
        })

        canvas.addEventListener("mousemove", { ev ->
            val e = ev as MouseEvent
            val (x, y) = mapClientCoords(e.clientX.toDouble(), e.clientY.toDouble())
            session.onPointerMove(x, y)
            if (isPointerDown) {
                boostInteractive(180.0)
            }
        })

        canvas.tabIndex = 0
        canvas.style.outline = "none"

        canvas.addEventListener("mousedown", { ev ->
            val e = ev as MouseEvent
            isPointerDown = true
            canvas.focus()
            val (x, y) = mapClientCoords(e.clientX.toDouble(), e.clientY.toDouble())
            val isRight = e.button.toInt() == 2
            session.onPointerMove(x, y)
            session.onPointerDown(x, y, isRight)
            boostInteractive(420.0)
        })

        window.addEventListener("mouseup", { ev ->
            val e = ev as MouseEvent
            if (isPointerDown) {
                isPointerDown = false
                if (e.button.toInt() == 0) {
                    val (x, y) = mapClientCoords(e.clientX.toDouble(), e.clientY.toDouble())
                    session.onPointerUp(x, y)
                }
                boostInteractive(250.0)
            }
        })

        canvas.addEventListener("contextmenu", { ev ->
            ev.preventDefault()
        })

        canvas.addEventListener(
            "wheel",
            { ev ->
                val e = ev as WheelEvent
                ev.preventDefault()
                val (x, y) = mapClientCoords(e.clientX.toDouble(), e.clientY.toDouble())
                session.onScroll2D(x, y, e.deltaX.toFloat() * 0.65f, e.deltaY.toFloat() * 0.65f)
                boostInteractive(220.0)
            },
            js("{ passive: false }"),
        )

        canvas.addEventListener(
            "touchstart",
            { ev ->
                ev.preventDefault()
                isPointerDown = true
                val touches = ev.asDynamic().touches
                if ((touches.length as Int) > 0) {
                    val t = touches[0]
                    val (x, y) = mapClientCoords((t.clientX as Number).toDouble(), (t.clientY as Number).toDouble())
                    lastTouchX = x
                    lastTouchY = y
                    session.onPointerMove(x, y)
                    session.onPointerDown(x, y, false)
                    boostInteractive(300.0)
                }
            },
            js("{ passive: false }"),
        )

        canvas.addEventListener(
            "touchmove",
            { ev ->
                ev.preventDefault()
                val touches = ev.asDynamic().touches
                if ((touches.length as Int) > 0) {
                    val t = touches[0]
                    val (x, y) = mapClientCoords((t.clientX as Number).toDouble(), (t.clientY as Number).toDouble())
                    val dx = lastTouchX - x
                    val dy = lastTouchY - y
                    lastTouchX = x
                    lastTouchY = y
                    session.onPointerMove(x, y)
                    if (kotlin.math.abs(dx) > 0.5f || kotlin.math.abs(dy) > 0.5f) {
                        session.onScroll2D(x, y, dx, dy)
                    }
                    boostInteractive(180.0)
                }
            },
            js("{ passive: false }"),
        )

        canvas.addEventListener(
            "touchend",
            { ev ->
                ev.preventDefault()
                isPointerDown = false
                val touches = ev.asDynamic().changedTouches
                if ((touches.length as Int) > 0) {
                    val t = touches[0]
                    val (x, y) = mapClientCoords((t.clientX as Number).toDouble(), (t.clientY as Number).toDouble())
                    session.onPointerUp(x, y)
                    boostInteractive(250.0)
                }
            },
            js("{ passive: false }"),
        )

        window.addEventListener("keydown", { ev ->
            val e = ev as KeyboardEvent
            if ((e.ctrlKey || e.metaKey) && (e.key == "Backspace" || e.key == "Delete")) {
                e.preventDefault()
                repeat(128) { session.onBackspace() }
                boostInteractive(250.0)
                return@addEventListener
            }
            if (!e.ctrlKey && !e.metaKey && !e.altKey) {
                when (e.key) {
                    "Backspace", "Delete" -> {
                        e.preventDefault()
                        session.onBackspace()
                        boostInteractive(250.0)
                    }
                    "PageDown" -> {
                        e.preventDefault()
                        session.onScroll(session.viewportWidth * 0.5f, session.viewportHeight * 0.5f, 260f)
                        boostInteractive(250.0)
                    }
                    "PageUp" -> {
                        e.preventDefault()
                        session.onScroll(session.viewportWidth * 0.5f, session.viewportHeight * 0.5f, -260f)
                        boostInteractive(250.0)
                    }
                    "ArrowDown" -> {
                        e.preventDefault()
                        session.onScroll(session.viewportWidth * 0.5f, session.viewportHeight * 0.5f, 56f)
                        boostInteractive(200.0)
                    }
                    "ArrowUp" -> {
                        e.preventDefault()
                        session.onScroll(session.viewportWidth * 0.5f, session.viewportHeight * 0.5f, -56f)
                        boostInteractive(200.0)
                    }
                    else -> if (e.key.length == 1) {
                        val code = e.key[0].code
                        if (code in 32..126) {
                            session.onKeyChar(e.key[0])
                            boostInteractive(250.0)
                        }
                    }
                }
            }
        })
    }

    private fun scheduleNextFrame() {
        if (disposed) return
        window.requestAnimationFrame { nowMs ->
            if (!disposed) {
                onAnimationFrame(nowMs)
                scheduleNextFrame()
            }
        }
    }

    private fun onAnimationFrame(nowMs: Double) {
        if (document.asDynamic().hidden == true) {
            return
        }

        if (syncViewportIfChanged()) {
            needsImmediateFrame = true
        }

        val elapsedMs = if (lastFrameMs == 0.0) 999.0 else (nowMs - lastFrameMs)
        val minInterval = if (isPointerDown || nowMs < interactiveUntilMs) {
            interactiveIntervalMs
        } else {
            ambientIntervalMs
        }

        if (!needsImmediateFrame && elapsedMs < minInterval) {
            return
        }
        needsImmediateFrame = false

        val nanos = (nowMs * 1_000_000.0).toLong()
        inDoFrame = true
        try {
            compositionHost.doFrame(nanos)
        } finally {
            inDoFrame = false
        }

        val dtSec = (elapsedMs / 1000.0).toFloat().coerceIn(0.001f, 0.25f)
        lastFrameMs = nowMs

        val logW = session.viewportWidth
        val logH = session.viewportHeight
        val physW = canvas.width
        val physH = canvas.height

        val gpu = webglBackend
        if (gpu != null) {
            session.flushPendingCommands()
            gpu.renderFrame(
                handle = session.nativeHandle,
                dtSec = dtSec,
                logicalW = logW,
                logicalH = logH,
                physicalW = physW,
                physicalH = physH,
            )
        } else if (ctx2d != null) {
            session.renderAndPresent(dtSec)
            val fbPtr = IguanodonNativeBridge.framebufferPtr(session.nativeHandle)
            val memBuf = IguanodonNativeBridge.wasmMemoryBuffer()
            if (fbPtr != 0 && memBuf != null) {
                val view = Uint8ClampedArray(memBuf, fbPtr, logW * logH * 4)
                val imageData = ImageData(view, logW, logH)
                ctx2d.putImageData(imageData, 0.0, 0.0)
            }
        }
    }

    fun dispose() {
        disposed = true
        snapshotObserver?.dispose()
        snapshotObserver = null
        webglBackend?.dispose()
        compositionHost.dispose()
        session.close()
    }
}

private class WebGl2GpuRenderer(
    private val gl: dynamic,
    private val program: dynamic,
    private val vao: dynamic,
    private val instanceTex: dynamic,
    private val showcaseTex: dynamic,
    private val glyphAtlasTex: dynamic,
    private val noiseLutTex: dynamic,
    private val iconAtlasTex: dynamic,
    private val locViewport: dynamic,
    private val locPointer: dynamic,
    private val locTimeSec: dynamic,
    private val locFlags: dynamic,
    private val locPixelScale: dynamic,
) {
    private var allocatedInstanceRows: Int = 64
    private var uploadedTexGen: Int = -1
    private var uploadedTexW: Int = 0
    private var uploadedTexH: Int = 0
    private var uploadedIconGen: Int = -1
    private var uploadedIconW: Int = 0
    private var uploadedIconH: Int = 0

    companion object {
        private fun compileShader(gl: dynamic, type: Int, source: String, label: String): dynamic {
            if (source.isBlank()) return null
            val sh = gl.createShader(type) ?: return null
            gl.shaderSource(sh, source)
            gl.compileShader(sh)
            val ok = gl.getShaderParameter(sh, gl.COMPILE_STATUS) as Boolean
            if (!ok) {
                val log = gl.getShaderInfoLog(sh)
                console.warn("[IguanodonWeb] WebGL2 $label compile failed:\n$log")
                gl.deleteShader(sh)
                return null
            }
            return sh
        }

        fun tryCreate(gl: dynamic, handle: Long): WebGl2GpuRenderer? {
            if (handle == 0L) return null
            val vertSrc = IguanodonNativeBridge.webgl2VertShaderSource()
            val fragSrc = IguanodonNativeBridge.webgl2FragShaderSource()
            val vs = compileShader(gl, gl.VERTEX_SHADER as Int, vertSrc, "vertex") ?: return null
            val fs = compileShader(gl, gl.FRAGMENT_SHADER as Int, fragSrc, "fragment")
            if (fs == null) {
                gl.deleteShader(vs)
                return null
            }

            val prog = gl.createProgram()
            gl.attachShader(prog, vs)
            gl.attachShader(prog, fs)
            gl.linkProgram(prog)
            gl.deleteShader(vs)
            gl.deleteShader(fs)
            val linked = gl.getProgramParameter(prog, gl.LINK_STATUS) as Boolean
            if (!linked) {
                val log = gl.getProgramInfoLog(prog)
                console.warn("[IguanodonWeb] WebGL2 program link failed:\n$log")
                gl.deleteProgram(prog)
                return null
            }

            gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1)
            gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, 0)
            gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, 0)

            val vao = gl.createVertexArray()
            gl.bindVertexArray(vao)

            val instanceTex = gl.createTexture()
            gl.activeTexture(gl.TEXTURE0)
            gl.bindTexture(gl.TEXTURE_2D, instanceTex)
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST)
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST)
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE)
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE)
            gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA32F, 128, 64, 0, gl.RGBA, gl.FLOAT, null)

            val showcaseTex = gl.createTexture()
            gl.activeTexture(gl.TEXTURE1)
            gl.bindTexture(gl.TEXTURE_2D, showcaseTex)
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR)
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR)
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE)
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE)
            val initWhite = Uint8Array(arrayOf<Byte>(28, 12, 20, -1))
            gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, initWhite)

            val glyphAtlasTex = gl.createTexture()
            gl.activeTexture(gl.TEXTURE2)
            gl.bindTexture(gl.TEXTURE_2D, glyphAtlasTex)
            val atlasPtr = IguanodonNativeBridge.glyphAtlasPtr()
            val atlasW = IguanodonNativeBridge.glyphAtlasWidth()
            val atlasH = IguanodonNativeBridge.glyphAtlasHeight()
            val atlasMem = IguanodonNativeBridge.wasmMemoryBuffer()
            if (atlasW > 0 && atlasH > 0 && atlasPtr != 0 && atlasMem != null) {
                val atlasBytes = Uint8Array(atlasMem, atlasPtr, atlasW * atlasH * 4)
                gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, atlasW, atlasH, 0, gl.RGBA, gl.UNSIGNED_BYTE, atlasBytes)
                gl.generateMipmap(gl.TEXTURE_2D)
                gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR)
            } else {
                gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, initWhite)
                gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR)
            }
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR)
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE)
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE)

            val noiseLutTex = gl.createTexture()
            gl.activeTexture(gl.TEXTURE3)
            gl.bindTexture(gl.TEXTURE_2D, noiseLutTex)
            val noisePtr = IguanodonNativeBridge.noiseLutPtr(handle)
            val noiseMem = IguanodonNativeBridge.wasmMemoryBuffer()
            if (noisePtr != 0 && noiseMem != null) {
                val noiseBytes = Uint8Array(noiseMem, noisePtr, 256 * 256 * 4)
                gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 256, 256, 0, gl.RGBA, gl.UNSIGNED_BYTE, noiseBytes)
            } else {
                gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, initWhite)
            }
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR)
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR)
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.REPEAT)
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.REPEAT)

            val iconAtlasTex = gl.createTexture()
            gl.activeTexture(gl.TEXTURE4)
            gl.bindTexture(gl.TEXTURE_2D, iconAtlasTex)
            gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, initWhite)
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR)
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR)
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE)
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE)

            gl.useProgram(prog)
            gl.uniform1i(gl.getUniformLocation(prog, "u_instance_tex"), 0)
            gl.uniform1i(gl.getUniformLocation(prog, "u_showcase_tex"), 1)
            gl.uniform1i(gl.getUniformLocation(prog, "u_glyph_atlas"), 2)
            gl.uniform1i(gl.getUniformLocation(prog, "u_noise_lut"), 3)
            val locIcon = gl.getUniformLocation(prog, "u_icon_atlas")
            if (locIcon != null) {
                gl.uniform1i(locIcon, 4)
            }

            return WebGl2GpuRenderer(
                gl = gl,
                program = prog,
                vao = vao,
                instanceTex = instanceTex,
                showcaseTex = showcaseTex,
                glyphAtlasTex = glyphAtlasTex,
                noiseLutTex = noiseLutTex,
                iconAtlasTex = iconAtlasTex,
                locViewport = gl.getUniformLocation(prog, "u_viewport"),
                locPointer = gl.getUniformLocation(prog, "u_pointer"),
                locTimeSec = gl.getUniformLocation(prog, "u_time_sec"),
                locFlags = gl.getUniformLocation(prog, "u_flags"),
                locPixelScale = gl.getUniformLocation(prog, "u_pixel_scale"),
            )
        }
    }

    fun renderFrame(
        handle: Long,
        dtSec: Float,
        logicalW: Int,
        logicalH: Int,
        physicalW: Int,
        physicalH: Int,
    ) {
        val instanceCount = IguanodonNativeBridge.prepareGpuFrame(handle, dtSec, logicalW, logicalH)
        val memBuf = IguanodonNativeBridge.wasmMemoryBuffer() ?: return

        val texGen = IguanodonNativeBridge.activeTextureGeneration(handle)
        if (texGen != uploadedTexGen) {
            val tw = IguanodonNativeBridge.activeTextureWidth(handle)
            val th = IguanodonNativeBridge.activeTextureHeight(handle)
            val tptr = IguanodonNativeBridge.activeTexturePtr(handle)
            if (tw > 0 && th > 0 && tptr != 0) {
                val texBytes = Uint8Array(memBuf, tptr, tw * th * 4)
                gl.activeTexture(gl.TEXTURE1)
                gl.bindTexture(gl.TEXTURE_2D, showcaseTex)
                if (tw == uploadedTexW && th == uploadedTexH) {
                    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, tw, th, gl.RGBA, gl.UNSIGNED_BYTE, texBytes)
                } else {
                    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, tw, th, 0, gl.RGBA, gl.UNSIGNED_BYTE, texBytes)
                    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR)
                    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR)
                    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE)
                    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE)
                    uploadedTexW = tw
                    uploadedTexH = th
                }
            }
            uploadedTexGen = texGen
        }

        val iconGen = IguanodonNativeBridge.iconAtlasGeneration(handle)
        if (iconGen > 0 && iconGen != uploadedIconGen) {
            val iw = IguanodonNativeBridge.iconAtlasWidth(handle)
            val ih = IguanodonNativeBridge.iconAtlasHeight(handle)
            val iptr = IguanodonNativeBridge.iconAtlasPtr(handle)
            if (iw > 0 && ih > 0 && iptr != 0) {
                val iconBytes = Uint8Array(memBuf, iptr, iw * ih * 4)
                gl.activeTexture(gl.TEXTURE4)
                gl.bindTexture(gl.TEXTURE_2D, iconAtlasTex)
                if (iw == uploadedIconW && ih == uploadedIconH) {
                    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, iw, ih, gl.RGBA, gl.UNSIGNED_BYTE, iconBytes)
                } else {
                    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, iw, ih, 0, gl.RGBA, gl.UNSIGNED_BYTE, iconBytes)
                    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR)
                    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR)
                    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE)
                    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE)
                    uploadedIconW = iw
                    uploadedIconH = ih
                }
            }
            uploadedIconGen = iconGen
        }

        val rows = IguanodonNativeBridge.gpuInstanceTexRows(handle)
        val instPtr = IguanodonNativeBridge.gpuInstancesPtr(handle)
        if (instanceCount > 0 && rows > 0 && instPtr != 0) {
            gl.activeTexture(gl.TEXTURE0)
            gl.bindTexture(gl.TEXTURE_2D, instanceTex)
            if (rows > allocatedInstanceRows) {
                allocatedInstanceRows = maxOf(rows, allocatedInstanceRows * 2)
                gl.texImage2D(
                    gl.TEXTURE_2D,
                    0,
                    gl.RGBA32F,
                    128,
                    allocatedInstanceRows,
                    0,
                    gl.RGBA,
                    gl.FLOAT,
                    null,
                )
            }
            val floatView = Float32Array(memBuf, instPtr, rows * 128 * 4)
            gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, 128, rows, gl.RGBA, gl.FLOAT, floatView)
        }

        val clearArgb = IguanodonNativeBridge.gpuClearArgb(handle)
        val cr = ((clearArgb ushr 16) and 0xFF) / 255f
        val cg = ((clearArgb ushr 8) and 0xFF) / 255f
        val cb = (clearArgb and 0xFF) / 255f

        gl.viewport(0, 0, physicalW, physicalH)
        gl.disable(gl.DEPTH_TEST)
        gl.disable(gl.CULL_FACE)
        gl.enable(gl.BLEND)
        gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ONE, gl.ONE_MINUS_SRC_ALPHA)
        gl.clearColor(cr, cg, cb, 1f)
        gl.clear(gl.COLOR_BUFFER_BIT)

        if (instanceCount > 0) {
            gl.useProgram(program)
            gl.bindVertexArray(vao)
            gl.activeTexture(gl.TEXTURE0)
            gl.bindTexture(gl.TEXTURE_2D, instanceTex)
            gl.activeTexture(gl.TEXTURE1)
            gl.bindTexture(gl.TEXTURE_2D, showcaseTex)
            gl.activeTexture(gl.TEXTURE2)
            gl.bindTexture(gl.TEXTURE_2D, glyphAtlasTex)
            gl.activeTexture(gl.TEXTURE3)
            gl.bindTexture(gl.TEXTURE_2D, noiseLutTex)
            gl.activeTexture(gl.TEXTURE4)
            gl.bindTexture(gl.TEXTURE_2D, iconAtlasTex)

            val pixelScale = (physicalW.toFloat() / logicalW.coerceAtLeast(1).toFloat()).coerceAtLeast(1f)
            gl.uniform2f(locViewport, logicalW.toFloat(), logicalH.toFloat())
            gl.uniform2f(locPointer, IguanodonNativeBridge.gpuPointerX(handle), IguanodonNativeBridge.gpuPointerY(handle))
            gl.uniform1f(locTimeSec, IguanodonNativeBridge.gpuTimeSec(handle))
            if (locFlags != null) gl.uniform1ui(locFlags, 0)
            if (locPixelScale != null) gl.uniform1f(locPixelScale, pixelScale)

            gl.drawArraysInstanced(gl.TRIANGLES, 0, 6, instanceCount)
        }
    }

    fun dispose() {
        try {
            gl.deleteTexture(instanceTex)
            gl.deleteTexture(showcaseTex)
            gl.deleteTexture(glyphAtlasTex)
            gl.deleteTexture(noiseLutTex)
            gl.deleteTexture(iconAtlasTex)
            gl.deleteVertexArray(vao)
            gl.deleteProgram(program)
        } catch (_: Throwable) {
        }
    }
}
