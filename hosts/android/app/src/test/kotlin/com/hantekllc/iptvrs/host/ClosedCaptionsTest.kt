package com.hantekllc.iptvrs.host

import androidx.media3.common.C
import androidx.media3.common.DataReader
import androidx.media3.common.Format
import androidx.media3.common.MimeTypes
import androidx.media3.common.util.ParsableByteArray
import androidx.media3.extractor.ExtractorOutput
import androidx.media3.extractor.SeekMap
import androidx.media3.extractor.TrackOutput
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class ClosedCaptionsTest {
    /** One `cc_data` pair: valid, of field 1 (`cc_type` 0) or 2 (1), or CEA-708 (2, 3). */
    private fun pair(
        type: Int,
        first: Int,
        second: Int,
    ) = listOf(0xf8 or 0x04 or type, odd(first), odd(second))

    private fun odd(byte: Int) = if (Integer.bitCount(byte and 0x7f) % 2 == 0) byte or 0x80 else byte and 0x7f

    private fun bytes(vararg pairs: List<Int>) = pairs.flatMap { it }.map { it.toByte() }.toByteArray()

    private fun channels(
        captions: CaptionChannels,
        vararg pairs: List<Int>,
    ): List<Int> {
        val data = bytes(*pairs)
        captions.reader().read(data, 0, data.size)
        return (1..4).filter { captions.carries(it) }
    }

    @Test
    fun controlCodesNameTheirChannel() {
        // Resume caption loading on each channel: field 1's CC1 and CC2,
        // field 2's CC3 (its own 0x15 code) and CC4.
        assertEquals(listOf(1), channels(CaptionChannels {}, pair(0, 0x14, 0x20)))
        assertEquals(listOf(2), channels(CaptionChannels {}, pair(0, 0x1c, 0x20)))
        assertEquals(listOf(3), channels(CaptionChannels {}, pair(1, 0x15, 0x20)))
        assertEquals(listOf(4), channels(CaptionChannels {}, pair(1, 0x1c, 0x2c)))
        // A preamble address names its channel too.
        assertEquals(listOf(1), channels(CaptionChannels {}, pair(0, 0x14, 0x60)))
    }

    @Test
    fun paddingTextXdsAndCea708NameNoChannel() {
        val captions = CaptionChannels {}
        val none =
            channels(
                captions,
                pair(0, 0x00, 0x00), // padding
                pair(0, 'H'.code, 'I'.code), // text
                pair(1, 0x01, 0x03), // XDS start (field 2)
                pair(2, 0x14, 0x20), // CEA-708 packet data
                pair(3, 0x14, 0x20), // CEA-708 packet start
                listOf(0xf8 or 0x00, odd(0x14), odd(0x20)), // not valid
            )
        assertEquals(emptyList<Int>(), none)
    }

    @Test
    fun badParityAndTextModeDoNotAdvertiseCaptions() {
        val captions = CaptionChannels {}
        val reader = captions.reader()
        val text =
            bytes(
                pair(0, 0x1c, 0x2b), // CC2 resumes the separate text service
                pair(0, 0x1c, 0x60), // its preamble does not resume captions
                pair(1, 0x1d, 0x20).let { listOf(it[0], it[1] xor 0x80, it[2]) },
            )
        reader.read(text, 0, text.size)
        assertFalse(captions.carries(2))
        assertFalse(captions.carries(4))

        val caption = bytes(pair(0, 0x1c, 0x20)) // resumes caption loading
        reader.read(caption, 0, caption.size)
        assertEquals(listOf(2), (1..4).filter { captions.carries(it) })
    }

    @Test
    fun eachChannelIsFoundOnceAndAResetForgetsThem() {
        var found = 0
        val captions = CaptionChannels { found++ }
        val stale = captions.reader()
        assertEquals(listOf(1, 3), channels(captions, pair(0, 0x14, 0x20), pair(1, 0x15, 0x20)))
        channels(captions, pair(0, 0x14, 0x2f), pair(1, 0x15, 0x2f))
        assertEquals(2, found)

        captions.reset()
        assertEquals(emptyList<Int>(), (1..4).filter { captions.carries(it) })
        // A reader of the stream before the reset no longer counts.
        val late = bytes(pair(0, 0x14, 0x20))
        stale.read(late, 0, late.size)
        assertFalse(captions.carries(1))
        assertEquals(listOf(1), channels(captions, pair(0, 0x14, 0x20)))
        assertEquals(3, found)
    }

    @Test
    fun aSampleIsReadWithinItsBounds() {
        val captions = CaptionChannels {}
        val data = bytes(pair(0, 0x14, 0x20), pair(1, 0x15, 0x20))
        // Part of the second pair is no pair.
        captions.reader().read(data, 3, 2)
        assertEquals(emptyList<Int>(), (1..4).filter { captions.carries(it) })
        captions.reader().read(data, 3, 3)
        assertEquals(listOf(3), (1..4).filter { captions.carries(it) })
    }

    /** Records what reaches it, as a sample queue would take it. */
    private class Sink : TrackOutput {
        val formats = mutableListOf<Format>()
        val data = mutableListOf<Byte>()

        override fun format(format: Format) {
            formats += format
        }

        override fun sampleData(
            input: DataReader,
            length: Int,
            allowEndOfInput: Boolean,
            sampleDataPart: Int,
        ): Int = throw UnsupportedOperationException()

        override fun sampleData(
            data: ParsableByteArray,
            length: Int,
            sampleDataPart: Int,
        ) {
            // Not through its read methods: they need Android's.
            this.data += data.data.copyOfRange(data.position, data.position + length).toList()
            data.position += length
        }

        override fun sampleMetadata(
            timeUs: Long,
            flags: Int,
            size: Int,
            offset: Int,
            cryptoData: TrackOutput.CryptoData?,
        ) = Unit
    }

    private class Output : ExtractorOutput {
        val tracks = mutableMapOf<Int, Sink>()

        override fun track(
            id: Int,
            type: Int,
        ): TrackOutput = Sink().also { tracks[id] = it }

        override fun endTracks() = Unit

        override fun seekMap(seekMap: SeekMap) = Unit
    }

    /** As Media3's caption readers write a picture's `cc_data`: the pairs after a 2-byte header. */
    private fun write(
        track: TrackOutput,
        pairs: ByteArray,
    ) {
        val buffer = ParsableByteArray(byteArrayOf(0x42, 0xff.toByte()) + pairs)
        buffer.skipBytes(2)
        track.sampleData(buffer, pairs.size)
    }

    @Test
    fun offeredCaptionTracksAreReadOnTheirWayThrough() {
        val captions = CaptionChannels {}
        val output = Output()
        val wrapped = CaptionExtractorOutput(output, captions.reader())
        val cc1 = wrapped.track(1, C.TRACK_TYPE_TEXT)
        cc1.format(ClosedCaptions.formats[0])
        val pairs = bytes(pair(0, 0x14, 0x20), pair(1, 0x15, 0x20))
        write(cc1, pairs)
        assertEquals(listOf(1, 3), (1..4).filter { captions.carries(it) })
        // The track takes them unchanged.
        assertEquals(listOf(ClosedCaptions.formats[0]), output.tracks.getValue(1).formats)
        assertArrayEquals(
            pairs,
            output.tracks
                .getValue(1)
                .data
                .toByteArray(),
        )

        // A declared rendition (an HLS CLOSED-CAPTIONS one) is listed anyway:
        // its samples are not read.
        val other = CaptionChannels {}
        val declared = CaptionExtractorOutput(Output(), other.reader()).track(2, C.TRACK_TYPE_TEXT)
        declared.format(
            Format
                .Builder()
                .setSampleMimeType(MimeTypes.APPLICATION_CEA608)
                .setAccessibilityChannel(1)
                .build(),
        )
        write(declared, pairs)
        assertFalse(other.carries(1))
    }

    @Test
    fun theTracksEventListsTheChannelsTheVideoCarriesByName() {
        // [PlayerTracks.event] lists a text track by its label from here, or
        // skips it (Media3's track groups need Android: the formats alone).
        val cea608 = { Format.Builder().setSampleMimeType(MimeTypes.APPLICATION_CEA608) }
        val declared = cea608().setAccessibilityChannel(3).setLabel("Español").build()
        val undeclared = cea608().build()
        val webvtt = Format.Builder().setSampleMimeType(MimeTypes.TEXT_VTT).build()
        val formats = ClosedCaptions.formats + listOf(declared, undeclared, webvtt)
        val captions = CaptionChannels {}

        // Nothing carried yet: only what the stream itself declared.
        assertEquals(
            listOf(null, null, null, null, "Español", "CC1", ""),
            formats.map { ClosedCaptions.textLabel(it, captions) },
        )
        val data = bytes(pair(0, 0x14, 0x20), pair(1, 0x15, 0x20))
        captions.reader().read(data, 0, data.size)
        assertEquals(
            listOf("CC1", null, "CC3", null, "Español", "CC1", ""),
            formats.map { ClosedCaptions.textLabel(it, captions) },
        )
        // Without the stream's channels, offered ones stay hidden.
        assertEquals(null, ClosedCaptions.textLabel(ClosedCaptions.formats[0], null))
        assertEquals("Español", ClosedCaptions.textLabel(declared, null))
    }

    @Test
    fun digitalCaptionsKeepTheirOwnLabelOrShowTheServiceNumber() {
        val builder = Format.Builder().setSampleMimeType(MimeTypes.APPLICATION_CEA708)
        assertEquals("CEA-708 1", ClosedCaptions.textLabel(builder.setAccessibilityChannel(1).build(), null))
        assertEquals("CEA-708 3", ClosedCaptions.textLabel(builder.setAccessibilityChannel(3).build(), null))
        assertEquals("Guide", ClosedCaptions.textLabel(builder.setLabel("Guide").build(), null))
    }

    /** Builds an ATSC caption-service descriptor with up to 31 entries. */
    private fun captionDescriptor(vararg entries: ByteArray): ByteArray =
        byteArrayOf(0x86.toByte(), (1 + entries.size * 6).toByte(), (0xe0 or entries.size).toByte()) +
            entries.reduce(ByteArray::plus)

    private fun captionEntry(
        language: String,
        type: Int,
        flags: Int,
    ): ByteArray = language.toByteArray(Charsets.US_ASCII) + byteArrayOf(type.toByte(), flags.toByte(), 0xff.toByte())

    @Test
    fun progressiveTsListsEachDeclaredDigitalService() {
        val declared = captionDescriptor(captionEntry("eng", 0x81, 0x7f), captionEntry("spa", 0x83, 0x3f))
        assertEquals(
            TsCaptionServices(
                listOf(DigitalCaptionService(1, "eng", true), DigitalCaptionService(3, "spa", false)),
                offerLegacy = false,
            ),
            tsCaptionServices(declared),
        )
    }

    @Test
    fun progressiveTsOffersLegacyFallbacksForMixedAndUndeclaredStreams() {
        val legacy = captionEntry("eng", 0x7e, 0x3f)
        val digital = captionEntry("spa", 0x83, 0x3f)
        assertEquals(
            TsCaptionServices(listOf(DigitalCaptionService(3, "spa", false)), offerLegacy = true),
            tsCaptionServices(captionDescriptor(legacy, digital)),
        )
        val fallback = TsCaptionServices(emptyList(), offerLegacy = true)
        assertEquals(fallback, tsCaptionServices(byteArrayOf()))
        assertEquals(fallback, tsCaptionServices(captionDescriptor(legacy)))
        assertEquals(fallback, tsCaptionServices(captionDescriptor(digital).copyOf(5)))
    }

    /**
     * A caption format as Media3 1.11.1's MPEG-2 `UserDataReader.createTracks`
     * (package-private) builds it: a new id, the rest copied.
     */
    private fun asMpeg2Reads(format: Format) =
        Format
            .Builder()
            .setId("1/256")
            .setContainerMimeType(MimeTypes.VIDEO_MP2T)
            .setSampleMimeType(format.sampleMimeType)
            .setSelectionFlags(format.selectionFlags)
            .setLanguage(format.language)
            .setAccessibilityChannel(format.accessibilityChannel)
            .setInitializationData(format.initializationData)
            .build()

    @Test
    fun offeredChannelsKeepTheirMarkThroughMpeg2sCaptionReader() {
        val read = ClosedCaptions.formats.map { asMpeg2Reads(it) }
        assertEquals(listOf(1, 2, 3, 4), read.map { ClosedCaptions.offered(it) })
        val captions = CaptionChannels {}
        // Nothing carried: none listed.
        assertEquals(listOf(null, null, null, null), read.map { ClosedCaptions.textLabel(it, captions) })

        // Media3 sends the same MPEG-2 caption sample to all four offered tracks.
        val output = CaptionExtractorOutput(Output(), captions.reader())
        val sample = bytes(pair(1, 0x15, 0x20))
        read.forEachIndexed { index, format ->
            val track = output.track(index, C.TRACK_TYPE_TEXT)
            track.format(format)
            write(track, sample)
        }
        assertEquals(listOf(null, null, "CC3", null), read.map { ClosedCaptions.textLabel(it, captions) })

        // A declared CEA-608 track with other initialization data is no offered one.
        val declared =
            Format
                .Builder()
                .setSampleMimeType(MimeTypes.APPLICATION_CEA608)
                .setAccessibilityChannel(1)
                .setInitializationData(listOf(byteArrayOf(1)))
                .build()
        assertEquals(null, ClosedCaptions.offered(declared))
    }
}
