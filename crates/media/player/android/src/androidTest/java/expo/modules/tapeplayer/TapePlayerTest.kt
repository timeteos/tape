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

    private fun until(condition: () -> Boolean) {
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(12)
        while (true) {
            var done = false
            main { done = condition() }
            if (done) return
            assertTrue("Condition timed out", System.nanoTime() < deadline)
            Thread.sleep(20)
        }
    }
    private fun broken(name: String): File = File(context.cacheDir, "player-test-$name.wav").also {
        files += it; it.writeText("not audio")
    }
    private fun replaceLast(paused: Boolean) {
        val a = wav("transaction-a", 6000); val b = wav("transaction-b", 6000); val c = wav("transaction-c", 6000)
        create()
        main { engine.setWindow(window(1, listOf(1 to a, 2 to b), current = 1)); engine.play() }
        await(JniProtocol.WINDOW, 1); await(JniProtocol.STARTED, 2)
        main {
            if (paused) engine.pause()
            engine.setWindow(JSONObject(window(2, listOf(1 to a, 3 to c), current = 1)).put("generation", "8").toString())
        }
        await(JniProtocol.WINDOW, 2)
        until { engine.player.playbackState == androidx.media3.common.Player.STATE_READY }
        if (!paused) assertEquals(8L, await(JniProtocol.STARTED, 3).generation)
        main { assertEquals("3", engine.player.currentMediaItem?.mediaId) }
        val remaining = mutableListOf<TapeEvent>(); events.drainTo(remaining)
        assertFalse((seen + remaining).any { it.kind == JniProtocol.ENDED || it.kind == JniProtocol.FAILED })
        if (paused) assertFalse(remaining.any { it.kind == JniProtocol.STARTED })
    }
    @Test fun replacingPlayingLastItemIsTransactional() = replaceLast(false)
    @Test fun replacingPausedLastItemIsTransactional() = replaceLast(true)

    @Test fun pausedPreparationFailuresWaitForPlayAndReplacedOnesAreDropped() {
        val bad = broken("paused-bad"); val good = wav("paused-good", 6000)
        create()
        main { engine.setWindow(window(1, listOf(1 to bad, 2 to good))) }
        await(JniProtocol.WINDOW, 1)
        until { engine.player.playerError != null }
        assertTrue(events.isEmpty())
        main { engine.play() }
        await(JniProtocol.FAILED, 1); await(JniProtocol.STARTED, 2)
        main { engine.pause(); engine.setWindow(window(2, listOf(3 to bad))) }
        await(JniProtocol.WINDOW, 2)
        until { engine.player.playerError != null }
        assertTrue(events.isEmpty())
        main { engine.setWindow(window(3, listOf(4 to good))); engine.play() }
        await(JniProtocol.WINDOW, 3); await(JniProtocol.STARTED, 4)
        assertFalse(seen.any { it.kind == JniProtocol.FAILED && it.id == 3L })
        main { engine.pause(); engine.setWindow(window(4, listOf(5 to bad))) }
        await(JniProtocol.WINDOW, 4)
        until { engine.player.playerError != null }
        assertTrue(events.isEmpty())
        main { engine.play() }
        await(JniProtocol.FAILED, 5); await(JniProtocol.ENDED, 5)
    }
    @Test fun goodBrokenGoodPlayingSequence() {
        val good = wav("around-bad", 600); val bad = broken("middle-bad")
        create()
        main { engine.setWindow(window(1, listOf(1 to good, 2 to bad, 3 to good))); engine.play() }
        await(JniProtocol.WINDOW, 1); await(JniProtocol.STARTED, 1)
        await(JniProtocol.FAILED, 2); await(JniProtocol.STARTED, 3); await(JniProtocol.ENDED, 3)
        assertEquals(listOf(1L, 3L), seen.filter { it.kind == JniProtocol.STARTED }.map { it.id })
    }
    @Test fun controllerCommandsAreConsistentAndIndexedSeeksAreIgnored() {
        val good = wav("controls", 6000)
        create()
        val availabilityEvents = mutableListOf<androidx.media3.common.Player.Commands>()
        main {
            // The command list is fixed even while ExoPlayer's own availability changes.
            engine.controls.availableCommands
            engine.controls.addListener(object : androidx.media3.common.Player.Listener {
                override fun onAvailableCommandsChanged(commands: androidx.media3.common.Player.Commands) {
                    assertEquals(commands, engine.controls.availableCommands)
                    for (i in 0 until commands.size()) assertTrue(engine.controls.isCommandAvailable(commands[i]))
                    availabilityEvents += commands
                }
            })
            engine.setWindow(window(1, listOf(1 to good)))
        }
        await(JniProtocol.WINDOW, 1)
        until { engine.player.playbackState == androidx.media3.common.Player.STATE_READY }
        main {
            assertTrue(availabilityEvents.isEmpty())
            val controls = engine.controls
            val blocked = listOf(androidx.media3.common.Player.COMMAND_SEEK_TO_MEDIA_ITEM,
                androidx.media3.common.Player.COMMAND_PREPARE, androidx.media3.common.Player.COMMAND_CHANGE_MEDIA_ITEMS,
                androidx.media3.common.Player.COMMAND_SET_MEDIA_ITEM, androidx.media3.common.Player.COMMAND_SET_REPEAT_MODE,
                androidx.media3.common.Player.COMMAND_SET_SHUFFLE_MODE)
            blocked.forEach { assertFalse(controls.isCommandAvailable(it)); assertFalse(controls.availableCommands.contains(it)) }
            assertTrue(controls.isCommandAvailable(androidx.media3.common.Player.COMMAND_SEEK_TO_NEXT))
            assertTrue(controls.isCommandAvailable(androidx.media3.common.Player.COMMAND_SEEK_TO_PREVIOUS))
            controls.seekTo(0, 900); controls.prepare(); controls.clearMediaItems()
            assertEquals(1, engine.player.mediaItemCount)
            assertEquals(0L, engine.player.currentPosition)
            controls.seekTo(androidx.media3.common.C.TIME_UNSET)
            controls.seekTo(-1)
        }
        assertEquals(JniProtocol.SEEK, await(JniProtocol.COMMAND, 0).value)
        assertEquals(JniProtocol.SEEK, await(JniProtocol.COMMAND, 0).value)
        assertTrue(events.isEmpty())
    }
    @Test fun serviceDestructionWhilePausedKeepsTheEngineAndPlayRestartsHosting() {
        val good = wav("service", 6000)
        val token = 12345L
        val intent = android.content.Intent(context, TapePlaybackService::class.java)
        try {
            main {
                TapePlayerHost.open(context, token) { events.add(it) }
                TapePlayerHost.dispatch(token, JniProtocol.SET_WINDOW, window(1, listOf(1 to good)), 0)
                context.startService(intent)
            }
            await(JniProtocol.WINDOW, 1)
            until { TapePlayerHost.isHosting() }
            var session: androidx.media3.session.MediaSession? = null
            main { session = TapePlayerHost.session(); context.stopService(intent) }
            until { !TapePlayerHost.isHosting() }
            assertTrue(events.isEmpty())
            main {
                assertSame(session, TapePlayerHost.session())
                TapePlayerHost.dispatch(token, JniProtocol.PLAY_OP, "", 0)
            }
            await(JniProtocol.STARTED, 1)
            until { TapePlayerHost.isHosting() }
            assertFalse(seen.any { it.kind == JniProtocol.CLOSED })
        } finally {
            main { TapePlayerHost.dispatch(token, JniProtocol.RELEASE, "", 0) }
            main { context.stopService(intent) }
        }
    }
    @Test fun transientAudioFocusLossReportsInterruptionAndResumesUnlessPaused() {
        val good = wav("focus", 12000)
        create()
        val audio = context.getSystemService(android.content.Context.AUDIO_SERVICE) as android.media.AudioManager
        val request = android.media.AudioFocusRequest.Builder(android.media.AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
            .setAudioAttributes(android.media.AudioAttributes.Builder().setUsage(android.media.AudioAttributes.USAGE_VOICE_COMMUNICATION).build())
            .setOnAudioFocusChangeListener({ }, android.os.Handler(android.os.Looper.getMainLooper())).build()
        try {
            main { engine.setWindow(window(1, listOf(1 to good))); engine.play() }
            await(JniProtocol.WINDOW, 1); await(JniProtocol.STARTED, 1)
            main { assertEquals(android.media.AudioManager.AUDIOFOCUS_REQUEST_GRANTED, audio.requestAudioFocus(request)) }
            assertEquals(1L, await(JniProtocol.INTERRUPTED, 0).value)
            main { assertTrue(engine.player.playWhenReady); audio.abandonAudioFocusRequest(request) }
            assertEquals(0L, await(JniProtocol.INTERRUPTED, 0).value)
            until { engine.player.isPlaying }
            main { audio.requestAudioFocus(request) }
            await(JniProtocol.INTERRUPTED, 0)
            main { engine.pause(); audio.abandonAudioFocusRequest(request) }
            until { engine.player.playbackSuppressionReason == androidx.media3.common.Player.PLAYBACK_SUPPRESSION_REASON_NONE }
            main { assertFalse(engine.player.playWhenReady); assertFalse(engine.player.isPlaying) }
            assertFalse(seen.any { it.kind == JniProtocol.COMMAND })
        } finally { main { audio.abandonAudioFocusRequest(request) } }
    }

    private fun windowDuringFocusLoss(replacement: Boolean) {
        val a = wav("held-focus-a", 12000); val b = wav("held-focus-b", 12000)
        create()
        val audio = context.getSystemService(android.content.Context.AUDIO_SERVICE) as android.media.AudioManager
        val request = android.media.AudioFocusRequest.Builder(android.media.AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
            .setAudioAttributes(android.media.AudioAttributes.Builder().setUsage(android.media.AudioAttributes.USAGE_VOICE_COMMUNICATION).build())
            .setOnAudioFocusChangeListener({ }, android.os.Handler(android.os.Looper.getMainLooper())).build()
        try {
            main { engine.setWindow(window(1, listOf(1 to a, 2 to b))); engine.play() }
            await(JniProtocol.WINDOW, 1); await(JniProtocol.STARTED, 1)
            main { assertEquals(android.media.AudioManager.AUDIOFOCUS_REQUEST_GRANTED, audio.requestAudioFocus(request)) }
            assertEquals(1L, await(JniProtocol.INTERRUPTED, 0).value)
            main {
                engine.setWindow(window(2, listOf(1 to a, 2 to b), current = if (replacement) 1 else 0,
                    condition = if (replacement) null else 1))
            }
            await(JniProtocol.WINDOW, 2)
            // Let preparation, rendering and focus callbacks settle while the
            // other focus owner deliberately keeps the transient request.
            Thread.sleep(400)
            main {
                assertTrue(engine.player.playWhenReady)
                assertFalse(engine.player.isPlaying)
                assertEquals(androidx.media3.common.Player.PLAYBACK_SUPPRESSION_REASON_TRANSIENT_AUDIO_FOCUS_LOSS,
                    engine.player.playbackSuppressionReason)
            }
            assertTrue("Unexpected events while focus held: $events", events.isEmpty())
            main { audio.abandonAudioFocusRequest(request) }
            assertEquals(0L, await(JniProtocol.INTERRUPTED, 0).value)
            if (replacement) await(JniProtocol.STARTED, 2)
            until { engine.player.isPlaying }
        } finally { main { audio.abandonAudioFocusRequest(request) } }
    }
    @Test fun refillDuringTransientFocusLossKeepsSuppression() = windowDuringFocusLoss(false)
    @Test fun replacementDuringTransientFocusLossKeepsSuppression() = windowDuringFocusLoss(true)

    @Test fun stopClearsInterruptionBookkeeping() {
        val a = wav("stop-focus", 12000)
        create()
        val audio = context.getSystemService(android.content.Context.AUDIO_SERVICE) as android.media.AudioManager
        val request = android.media.AudioFocusRequest.Builder(android.media.AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
            .setAudioAttributes(android.media.AudioAttributes.Builder().setUsage(android.media.AudioAttributes.USAGE_VOICE_COMMUNICATION).build())
            .setOnAudioFocusChangeListener({ }, android.os.Handler(android.os.Looper.getMainLooper())).build()
        try {
            main { engine.setWindow(window(1, listOf(1 to a))); engine.play() }
            await(JniProtocol.WINDOW, 1); await(JniProtocol.STARTED, 1)
            main { audio.requestAudioFocus(request) }
            assertEquals(1L, await(JniProtocol.INTERRUPTED, 0).value)
            main { engine.stop() }
            assertEquals(0L, await(JniProtocol.INTERRUPTED, 0).value)
            main { audio.abandonAudioFocusRequest(request); engine.setWindow(window(2, listOf(2 to a))); engine.play() }
            await(JniProtocol.WINDOW, 2); await(JniProtocol.STARTED, 2)
            main { audio.requestAudioFocus(request) }
            assertEquals(1L, await(JniProtocol.INTERRUPTED, 0).value)
        } finally { main { audio.abandonAudioFocusRequest(request) } }
    }

}
