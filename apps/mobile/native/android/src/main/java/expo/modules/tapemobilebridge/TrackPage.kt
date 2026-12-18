package expo.modules.tapemobilebridge

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import android.graphics.Typeface
import android.graphics.drawable.Drawable
import android.text.TextPaint
import android.text.TextUtils
import android.view.GestureDetector
import android.view.MotionEvent
import androidx.core.content.res.ResourcesCompat
import com.bumptech.glide.Glide
import com.bumptech.glide.load.resource.bitmap.CenterCrop
import com.bumptech.glide.load.resource.bitmap.RoundedCorners
import com.bumptech.glide.request.target.CustomTarget
import com.bumptech.glide.request.transition.Transition
import expo.modules.kotlin.AppContext
import expo.modules.kotlin.viewevent.EventDispatcher
import expo.modules.kotlin.records.Field
import expo.modules.kotlin.records.Record
import expo.modules.kotlin.views.ExpoView

class TrackLabel : Record {
    @Field var mark: String = ""
    /** On the selected remote player: its screen (`assets/icons/monitor.svg`) instead of [mark]. */
    @Field var onRemote: Boolean = false
    @Field var id: String = ""
    @Field var title: String = ""
    @Field var subtitle: String = ""
    @Field var duration: String = ""
    @Field var artwork: String? = null
    @Field var remote: Boolean = false
    @Field var current: Boolean = false
}

class TrackPageColors : Record {
    @Field var statusOnLeft: Boolean = true
    @Field var text: Int = 0
    @Field var muted: Int = 0
    @Field var surface: Int = 0
    @Field var accent: Int = 0
    @Field var accentTint: Int = 0
}

/** A page of already-loaded tracks behind the interactive rows. Android can
 * scroll this display list without asking React to bind the next screen. */
class TrackPage(context: Context, appContext: AppContext) : ExpoView(context, appContext) {
    private val density = resources.displayMetrics.density
    private val sp = resources.displayMetrics.scaledDensity
    private val regular = ResourcesCompat.getFont(context, R.font.tape_widget_plex_regular)
    private val title = TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
        typeface = regular
        textSize = 15 * sp
    }
    private val sub = TextPaint(Paint.ANTI_ALIAS_FLAG).apply { typeface = regular; textSize = 12 * sp }
    private val duration = TextPaint(Paint.ANTI_ALIAS_FLAG).apply { typeface = Typeface.MONOSPACE; textSize = 12 * sp }
    private val cover = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
    // `assets/icons/monitor.svg` at the resting check's size (11 of its 16 units).
    private val screenUnit = 11 * density / 16
    private val screen = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = 1.2f * screenUnit
    }
    private val targets = mutableMapOf<String, CustomTarget<Bitmap>>()
    private val bitmaps = mutableMapOf<String, Bitmap>()
    private val box = RectF()
    private val left = 32 * density
    private val edge = 44 * density
    private val textX = left + edge + 12 * density
    private data class Line(val title: String, val subtitle: String, val durationX: Float)
    private var lines = emptyList<Line>()
    var labels: List<TrackLabel> = emptyList()
        set(value) {
            clearCovers()
            field = value
            fitText()
            invalidate()
        }
    var palette = TrackPageColors()
        set(value) { field = value; invalidate() }

    private val onTrackTouch by EventDispatcher()
    private var pressedId: String? = null
    private val taps = GestureDetector(context, object : GestureDetector.SimpleOnGestureListener() {
        override fun onDown(event: MotionEvent): Boolean {
            val index = if (height > 0) (event.y * labels.size / height).toInt() else -1
            pressedId = labels.getOrNull(index)?.id
            return pressedId != null
        }
        override fun onSingleTapUp(event: MotionEvent): Boolean {
            sendTouch(event, false)
            return true
        }
        override fun onLongPress(event: MotionEvent) { sendTouch(event, true) }
    })

    private fun sendTouch(event: MotionEvent, longPress: Boolean) {
        val id = pressedId ?: return
        pressedId = null
        val root = IntArray(2)
        rootView.getLocationOnScreen(root)
        onTrackTouch(mapOf("id" to id, "longPress" to longPress,
            "pageX" to (event.rawX - root[0]) / density, "pageY" to (event.rawY - root[1]) / density))
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        taps.onTouchEvent(event)
        if (event.actionMasked == MotionEvent.ACTION_CANCEL) pressedId = null
        return true
    }

    init { setWillNotDraw(false) }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        if (w != oldw) fitText()
    }

    private fun fitText() {
        lines = labels.map { row ->
            val durationX = width - left - duration.measureText(row.duration)
            val room = (durationX - 12 * density - textX).coerceAtLeast(0f)
            Line(
                TextUtils.ellipsize(row.title, title, room, TextUtils.TruncateAt.END).toString(),
                TextUtils.ellipsize(row.subtitle, sub, room, TextUtils.TruncateAt.END).toString(),
                durationX
            )
        }
    }

    private fun clearCovers() {
        val manager = Glide.with(context.applicationContext)
        targets.values.forEach { manager.clear(it) }
        targets.clear()
        bitmaps.clear()
    }

    override fun onDetachedFromWindow() {
        clearCovers()
        super.onDetachedFromWindow()
    }

    private fun load(path: String) {
        if (targets.containsKey(path)) return
        val size = edge.toInt().coerceAtLeast(1)
        val target = object : CustomTarget<Bitmap>(size, size) {
            override fun onResourceReady(resource: Bitmap, transition: Transition<in Bitmap>?) {
                bitmaps[path] = resource
                invalidate()
            }
            override fun onLoadCleared(placeholder: Drawable?) { bitmaps.remove(path) }
        }
        targets[path] = target
        Glide.with(context.applicationContext).asBitmap().load(path)
            .transform(CenterCrop(), RoundedCorners((6 * density).toInt().coerceAtLeast(1)))
            .into(target)
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        if (labels.isEmpty()) return
        val rowHeight = height.toFloat() / labels.size
        sub.color = palette.muted
        duration.color = palette.muted
        labels.forEachIndexed { index, row ->
            val y = (index + 0.5f) * rowHeight
            if (row.current) {
                cover.color = palette.accentTint
                canvas.drawRect(0f, index * rowHeight, width.toFloat(), (index + 1) * rowHeight, cover)
            }
            box.set(left, y - edge / 2, left + edge, y + edge / 2)
            cover.color = palette.surface
            canvas.drawRoundRect(box, 6 * density, 6 * density, cover)
            row.artwork?.let { path ->
                val bitmap = bitmaps[path]
                if (bitmap == null) load(path)
                else canvas.drawBitmap(bitmap, null, box, cover)
            }
            if (row.current) {
                cover.color = 0x8c000000.toInt()
                canvas.drawRoundRect(box, 6 * density, 6 * density, cover)
                cover.color = palette.accent
                val x = box.centerX()
                canvas.drawRect(x - 5 * density, y - 6 * density, x - density, y + 6 * density, cover)
                canvas.drawRect(x + density, y - 6 * density, x + 5 * density, y + 6 * density, cover)
            }
            title.color = when {
                row.current -> palette.accent
                row.remote -> palette.muted
                else -> palette.text
            }
            val markX = if (palette.statusOnLeft) left / 2 else width - left / 2
            if (row.onRemote) drawScreen(canvas, markX, y)
            else canvas.drawText(row.mark, markX - sub.measureText(row.mark) / 2, y - (sub.ascent() + sub.descent()) / 2, sub)
            val line = lines[index]
            canvas.drawText(line.title, textX, y - 2 * density, title)
            canvas.drawText(line.subtitle, textX, y + 15 * density, sub)
            canvas.drawText(row.duration, line.durationX, y - (duration.ascent() + duration.descent()) / 2, duration)
        }
    }

    /** The remote player's screen, centered on ([x], [y]): its outline, then its stand. */
    private fun drawScreen(canvas: Canvas, x: Float, y: Float) {
        val u = screenUnit
        val ox = x - 8 * u
        val oy = y - 8 * u
        screen.color = palette.accent
        box.set(ox + 2.4f * u, oy + 3 * u, ox + 13.6f * u, oy + 10.6f * u)
        canvas.drawRoundRect(box, u, u, screen)
        canvas.drawLine(ox + 8 * u, oy + 10.6f * u, ox + 8 * u, oy + 13.2f * u, screen)
        canvas.drawLine(ox + 5.2f * u, oy + 13.2f * u, ox + 10.8f * u, oy + 13.2f * u, screen)
    }
}
