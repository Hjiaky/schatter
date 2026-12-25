package de.schatter.android.ui.parts

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.LuminanceSource
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import com.google.zxing.qrcode.decoder.ErrorCorrectionLevel
import com.google.zxing.qrcode.encoder.ByteMatrix
import com.google.zxing.qrcode.encoder.Encoder
import de.schatter.android.ui.theme.RadiusS
import kotlin.math.floor

/** QR codes, made and read by ZXing, which needs no services of the phone's. */
internal object Qr {
    /** Longer than this is no address: the text of a link is read to 2048. */
    private const val MOST = 2048
    private val HINTS = mapOf(DecodeHintType.TRY_HARDER to true)

    /** The fields of the code for [text], 1 where dark, without the edge it needs; null for one that holds more than a link. */
    fun of(text: String): ByteMatrix? =
        if (text.isEmpty() || text.length > MOST) null else runCatching { Encoder.encode(text, ErrorCorrectionLevel.M).matrix }.getOrNull()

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

/** [text] as a code to be scanned; [label] says what it is to whoever cannot see it. */
@Composable
fun QrCode(text: String, label: String, modifier: Modifier = Modifier) {
    val code = remember(text) { Qr.of(text) } ?: return
    Canvas(
        modifier.widthIn(max = 280.dp).fillMaxWidth().aspectRatio(1f).clip(RoundedCornerShape(RadiusS)).background(Color.White)
            .semantics { contentDescription = label; role = Role.Image },
    ) {
        // Whole pixels, or thin lines show between the fields.
        val field = floor(size.width / (code.width + 8))
        val edge = floor((size.width - field * code.width) / 2)
        for (y in 0 until code.height) for (x in 0 until code.width) {
            if (code.get(x, y).toInt() == 1) drawRect(Color.Black, Offset(edge + x * field, edge + y * field), Size(field, field))
        }
    }
}
