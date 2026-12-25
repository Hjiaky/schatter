package de.schatter.android.ui.setup

import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.LuminanceSource
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader

/** Reads QR codes out of the camera's pictures (ZXing's reader, which needs no services of the phone's). */
internal object Qr {
    /** Longer than this is no address: the text of a link is read to 2048. */
    private const val MOST = 2048
    private val HINTS = mapOf(DecodeHintType.TRY_HARDER to true)

    /**
     * The text of the code in a picture of which [luma] is the brightness, a byte for each point and
     * [stride] of them for each line; null where there is none. Dark on light, or light on dark.
     */
    fun read(luma: ByteArray, width: Int, height: Int, stride: Int = width): String? {
        if (width <= 0 || height <= 0 || stride < width || luma.size < stride.toLong() * (height - 1) + width) return null
        // The last line may end where the picture does: ZXing wants whole ones.
        val rows = if (luma.size < stride * height) luma.copyOf(stride * height) else luma
        val source = PlanarYUVLuminanceSource(rows, stride, height, 0, 0, width, height, false)
        return read(source) ?: read(source.invert())
    }

    private fun read(source: LuminanceSource): String? = try {
        QRCodeReader().decode(BinaryBitmap(HybridBinarizer(source)), HINTS).text.takeIf { it.length <= MOST }
    } catch (_: Exception) {
        // None there, or one that is damaged, by accident or on purpose.
        null
    }
}
