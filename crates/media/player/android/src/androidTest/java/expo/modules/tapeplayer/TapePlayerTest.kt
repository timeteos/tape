package expo.modules.tapeplayer

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.After
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

@RunWith(AndroidJUnit4::class)
class TapePlayerTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val events = LinkedBlockingQueue<TapeEvent>()
    private val seen = mutableListOf<TapeEvent>()
    private lateinit var engine: TapePlayer
    private val files = mutableListOf<File>()
    private fun main(action: () -> Unit) = instrumentation.runOnMainSync(action)
    private fun create() = main { engine = TapePlayer(context, { events.add(it) }) }
    @After fun cleanup() {
        if (::engine.isInitialized) main { engine.release() }
        files.forEach { it.delete() }
    }
    private fun wav(name: String, ms: Int): File {
        val file = File(context.cacheDir, "player-test-$name.wav"); files += file
        val count = 44100 * ms / 1000
        val data = ByteBuffer.allocate(44 + count * 2).order(ByteOrder.LITTLE_ENDIAN)
        data.put("RIFF".toByteArray()).putInt(36 + count * 2).put("WAVEfmt ".toByteArray()).putInt(16)
        data.putShort(1).putShort(1).putInt(44100).putInt(88200).putShort(2).putShort(16)
        data.put("data".toByteArray()).putInt(count * 2)
        repeat(count) { data.putShort((kotlin.math.sin(it * 2 * Math.PI * 440 / 44100) * 1000).toInt().toShort()) }
        file.writeBytes(data.array()); return file
    }
    private fun window(seq: Int, ids: List<Pair<Int, File>>, current: Int = 0, condition: Int? = null): String {
        val items = JSONArray()
        ids.forEach { (id, file) -> items.put(JSONObject().put("id", id.toString()).put("path", file.absolutePath)
            .put("title", "Track $id").put("artist", "Tape").put("album", "Tests").put("duration_ms", 1000)) }
        return JSONObject().put("seq", seq.toString()).put("generation", "7").put("current", current)
            .put("if_playing", condition?.toString() ?: JSONObject.NULL).put("items", items).toString()
    }
    private fun await(kind: Int, id: Long, timeout: Long = 12): TapeEvent {
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(timeout)
        while (true) {
            val left = deadline - System.nanoTime()
            assertTrue("Missing $kind/$id, received $seen", left > 0)
            val event = events.poll(left, TimeUnit.NANOSECONDS) ?: error("Missing $kind/$id, received $seen")
            seen += event
            if (event.kind == kind && event.id == id) return event
        }
    }
    @Test fun naturalTransitionAndEnd() {
        val a = wav("a", 700); val b = wav("b", 700)
        create()
        main { engine.setWindow(window(1, listOf(1 to a, 2 to b))); engine.play() }
        assertEquals(1L, await(0, 1).value)
        assertEquals(7L, await(1, 1).generation)
        await(1, 2); await(2, 2)
        assertEquals(listOf(1L, 2L), seen.filter { it.kind == 1 }.map { it.id })
        assertEquals(0, seen.first().kind)
    }
    @Test fun refillKeepsCurrentAndRejectsStaleCondition() {
        val a = wav("long", 4500); val b = wav("next", 600); val c = wav("replacement", 600)
        create()
        main { engine.setWindow(window(1, listOf(0 to b, 1 to a, 2 to b), current = 1)); engine.play() }
        await(0, 1); await(1, 1)
        // Seek makes a reset to zero observable without waiting for a long track.
        main { engine.seek(1200); engine.setWindow(window(2, listOf(1 to a, 3 to c), condition = 1)) }
        assertEquals(1L, await(0, 2).value)
        main {
            assertEquals("1", engine.player.currentMediaItem?.mediaId)
            assertTrue(engine.player.currentPosition >= 1100)
            assertEquals("3", engine.player.getMediaItemAt(1).mediaId)
            engine.setWindow(window(3, listOf(2 to b), condition = 99))
        }
        assertEquals(0L, await(0, 3).value)
        main { engine.seek(4400) }
        await(1, 3); await(2, 3)
        assertEquals(listOf(1L, 3L), seen.filter { it.kind == 1 }.map { it.id })
    }
    @Test fun brokenFileIsReportedAndNextPlays() {
        val broken = File(context.cacheDir, "player-test-broken.wav"); files += broken; broken.writeText("not audio")
        val good = wav("good", 700)
        create()
        main { engine.setWindow(window(1, listOf(1 to broken, 2 to good))); engine.play() }
        await(0, 1); assertTrue(await(3, 1).reason.isNotEmpty()); await(1, 2); await(2, 2)
        assertFalse(seen.any { it.kind == 1 && it.id == 1L })
    }
    @Test fun pausedSelectionSystemControlsAndRelease() {
        val a = wav("paused", 2500)
        create()
        main { engine.setWindow(window(1, listOf(1 to a))) }
        await(0, 1)
        main {
            engine.controls.play(); engine.controls.pause(); engine.controls.seekToNext()
            engine.controls.seekToPrevious(); engine.controls.seekTo(800)
            assertFalse(engine.player.playWhenReady)
            assertEquals(0L, engine.player.currentPosition)
        }
        assertEquals(0L, await(4, 0).value)
        assertEquals(1L, await(4, 0).value)
        assertEquals(2L, await(4, 0).value)
        assertEquals(3L, await(4, 0).value)
        assertEquals(4L, await(4, 800).value)
        assertFalse(seen.any { it.kind == 1 })
        main { engine.release() }
        await(9, 0)
    }
    @Test fun explicitMoveChangesGenerationAndSameOccurrenceKeepsPosition() {
        val a = wav("explicit-a", 4000); val b = wav("explicit-b", 4000)
        create()
        main { engine.setWindow(window(1, listOf(1 to a, 2 to b))); engine.play() }
        await(0, 1); await(1, 1)
        val move = JSONObject(window(2, listOf(1 to a, 2 to b), current = 1)).put("generation", "8").toString()
        main { engine.setWindow(move) }
        await(0, 2); assertEquals(8L, await(1, 2).generation)
        main {
            engine.seek(1500)
            engine.setWindow(JSONObject(move).put("seq", "3").toString())
            assertTrue(engine.player.currentPosition >= 1400)
            engine.pause()
            engine.setWindow(JSONObject(window(4, listOf(1 to a, 2 to b))).put("generation", "9").toString())
        }
        await(0, 3); await(0, 4)
        assertFalse(events.any { it.kind == 1 })
        main { engine.play() }
        assertEquals(9L, await(1, 1).generation)
    }
    @Test fun lastBrokenItemEndsAndStopForgetsWindow() {
        val broken = File(context.cacheDir, "player-test-final-broken.wav")
        files += broken; broken.writeText("not audio")
        create()
        main { engine.setWindow(window(1, listOf(1 to broken))); engine.play() }
        await(0, 1); await(3, 1); await(2, 1)
        main {
            engine.stop()
            assertEquals(0, engine.player.mediaItemCount)
            assertEquals(0L, engine.player.currentPosition)
        }
    }

}
