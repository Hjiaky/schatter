package de.schatter.android.ui.setup

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.ImageFormat
import android.graphics.Matrix
import android.graphics.RectF
import android.graphics.SurfaceTexture
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.media.ImageReader
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.util.Log
import android.util.Size
import android.view.Surface
import android.view.TextureView
import de.schatter.android.ui.parts.Qr
import kotlin.math.abs
import kotlin.math.max

/**
 * The back camera, shown in a view and searched for a QR code. Camera2 as it is: a library for it
 * would be larger than all of this screen. The camera runs while the view has a surface; [onCode]
 * and [onFail] are called on the main thread. Pictures are looked at and forgotten.
 */
internal class QrCamera(
    private val context: Context,
    private val onCode: (String) -> Unit,
    private val onFail: () -> Unit,
) : TextureView.SurfaceTextureListener {
    private val main = Handler(Looper.getMainLooper())
    private var run: Run? = null

    @Suppress("DEPRECATION") // Its replacement is not there before Android 11.
    private fun turned(): Int = (context.getSystemService(Context.WINDOW_SERVICE) as android.view.WindowManager).defaultDisplay.rotation

    fun view(): TextureView = TextureView(context).also { view ->
        view.surfaceTextureListener = this
        this.view = view
    }

    private var view: TextureView? = null

    override fun onSurfaceTextureAvailable(texture: SurfaceTexture, width: Int, height: Int) {
        run?.close()
        run = try {
            Run(texture).also { fit(width, height, it) }
        } catch (e: Exception) {
            Log.w("schatter", "no camera", e)
            main.post(onFail)
            null
        }
    }

    override fun onSurfaceTextureSizeChanged(texture: SurfaceTexture, width: Int, height: Int) {
        run?.let { fit(width, height, it) }
    }

    override fun onSurfaceTextureUpdated(texture: SurfaceTexture) = Unit

    override fun onSurfaceTextureDestroyed(texture: SurfaceTexture): Boolean {
        close()
        return true
    }

    fun close() {
        run?.close()
        run = null
    }

    private fun fit(width: Int, height: Int, run: Run) {
        view?.setTransform(cover(width.toFloat(), height.toFloat(), run.size.width, run.size.height, run.sideways, turned()))
    }

    /** One time the camera is on. Everything of it happens on a thread of its own. */
    @SuppressLint("MissingPermission") // Asked for by the screen (Scan.kt); without it this throws, which is said.
    private inner class Run(texture: SurfaceTexture) {
        private val thread = HandlerThread("schatter-qr").apply { start() }
        private val handler = Handler(thread.looper)
        private val surface: Surface
        private val reader: ImageReader
        val size: Size
        val sideways: Boolean
        /** Whether it keeps what it sees sharp by itself. */
        private val follows: Boolean
        @Volatile private var over = false
        private var device: CameraDevice? = null

        init {
            try {
                val manager = context.getSystemService(CameraManager::class.java)
                val ids = manager.cameraIdList
                fun facing(id: String) = manager.getCameraCharacteristics(id).get(CameraCharacteristics.LENS_FACING)
                val id = ids.firstOrNull { facing(it) == CameraCharacteristics.LENS_FACING_BACK } ?: ids.first()
                val about = manager.getCameraCharacteristics(id)
                val sizes = about.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)!!.getOutputSizes(ImageFormat.YUV_420_888)
                // Enough for a code across a room's table, and little to look through.
                size = sizes.minBy { abs(it.width.toLong() * it.height - 1280L * 720) }
                sideways = (about.get(CameraCharacteristics.SENSOR_ORIENTATION) ?: 90) % 180 != 0
                follows = about.get(CameraCharacteristics.CONTROL_AF_AVAILABLE_MODES)
                    ?.contains(CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE) == true
                texture.setDefaultBufferSize(size.width, size.height)
                surface = Surface(texture)
                reader = ImageReader.newInstance(size.width, size.height, ImageFormat.YUV_420_888, 2)
                reader.setOnImageAvailableListener(::look, handler)
                manager.openCamera(id, Opened(), handler)
            } catch (e: Exception) {
                thread.quitSafely()
                throw e
            }
        }

        private fun look(from: ImageReader) {
            val text = try {
                from.acquireLatestImage()?.use { image ->
                    val plane = image.planes[0]
                    if (over || plane.pixelStride != 1) return
                    val luma = ByteArray(plane.buffer.remaining()).also(plane.buffer::get)
                    Qr.read(luma, image.width, image.height, plane.rowStride)
                }
            } catch (_: IllegalStateException) {
                null // Closed meanwhile.
            }
            if (text != null) main.post { if (!over) onCode(text) }
        }

        private fun fail() {
            if (!over) main.post { if (!over) onFail() }
        }

        private inner class Opened : CameraDevice.StateCallback() {
            override fun onOpened(camera: CameraDevice) {
                device = camera
                if (over) return camera.close()
                try {
                    val request = camera.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW).apply {
                        addTarget(surface)
                        addTarget(reader.surface)
                        if (follows) set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE)
                    }.build()
                    @Suppress("DEPRECATION") // Its replacement is not there before Android 9.
                    camera.createCaptureSession(listOf(surface, reader.surface), object : CameraCaptureSession.StateCallback() {
                        override fun onConfigured(session: CameraCaptureSession) {
                            try {
                                if (!over) session.setRepeatingRequest(request, null, handler)
                            } catch (_: Exception) {
                                fail()
                            }
                        }

                        override fun onConfigureFailed(session: CameraCaptureSession) = fail()
                    }, handler)
                } catch (_: Exception) {
                    fail()
                }
            }

            override fun onClosed(camera: CameraDevice) {
                reader.close()
                surface.release()
                thread.quitSafely()
            }

            override fun onDisconnected(camera: CameraDevice) {
                camera.close()
                fail()
            }

            override fun onError(camera: CameraDevice, error: Int) {
                camera.close()
                fail()
            }
        }

        /** The rest goes once the camera says that it is closed; one that is still being opened is closed then. */
        fun close() {
            over = true
            handler.post { device?.close() }
        }
    }
}

/**
 * How a view of [width] by [height] draws the camera's picture so that it stands upright, keeps its
 * proportions and covers the view. A `TextureView` stretches the picture over itself, upright for
 * the way the phone is held as a rule; [turned] is by how many quarters it is held otherwise
 * (`Surface.ROTATION_…`), [sideways] whether the sensor lies across the phone, as nearly all do.
 */
internal fun cover(width: Float, height: Float, pictureWidth: Int, pictureHeight: Int, sideways: Boolean, turned: Int): Matrix {
    val (w, h) = if (sideways) pictureHeight to pictureWidth else pictureWidth to pictureHeight
    val x = width / 2
    val y = height / 2
    val across = turned % 2 != 0
    val scale = max(width / (if (across) h else w), height / (if (across) w else h))
    return Matrix().apply {
        setRectToRect(RectF(0f, 0f, width, height), RectF(x - w / 2f, y - h / 2f, x + w / 2f, y + h / 2f), Matrix.ScaleToFit.FILL)
        postRotate(-90f * turned, x, y)
        postScale(scale, scale, x, y)
    }
}
