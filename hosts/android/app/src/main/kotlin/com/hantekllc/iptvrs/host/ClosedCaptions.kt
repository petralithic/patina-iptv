package com.hantekllc.iptvrs.host

import android.net.Uri
import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.DataReader
import androidx.media3.common.Format
import androidx.media3.common.MimeTypes
import androidx.media3.common.util.CodecSpecificDataUtil
import androidx.media3.common.util.ExperimentalApi
import androidx.media3.common.util.ParsableByteArray
import androidx.media3.common.util.TimestampAdjuster
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.analytics.PlayerId
import androidx.media3.exoplayer.hls.HlsExtractorFactory
import androidx.media3.exoplayer.hls.HlsMediaChunkExtractor
import androidx.media3.extractor.DefaultExtractorsFactory
import androidx.media3.extractor.Extractor
import androidx.media3.extractor.ExtractorInput
import androidx.media3.extractor.ExtractorOutput
import androidx.media3.extractor.ExtractorsFactory
import androidx.media3.extractor.PositionHolder
import androidx.media3.extractor.SeekMap
import androidx.media3.extractor.TrackOutput
import androidx.media3.extractor.text.DefaultSubtitleParserFactory
import androidx.media3.extractor.text.SubtitleParser
import androidx.media3.extractor.ts.DefaultTsPayloadReaderFactory
import androidx.media3.extractor.ts.TsExtractor
import androidx.media3.extractor.ts.TsPayloadReader

/**
 * North American closed captions (CEA-608, line 21) in a stream's video
 * pictures, the way US, Canadian and Mexican channels carry them (#768).
 *
 * Media3 reads them only where something declares them: an HLS
 * `CLOSED-CAPTIONS` rendition or an ATSC caption service descriptor. A
 * plain MPEG-TS stream (and the relay's live TS) has neither, so its
 * captions never became a track. Here every MPEG-TS or HLS stream without
 * a declaration offers the four caption channels CC1 to CC4
 * ([formats]), and [CaptionChannels] tells which of them the video
 * actually carries: only those are listed ([textLabel]), so a stream without
 * captions still has no subtitles. A declared rendition is listed as
 * declared.
 */
@OptIn(UnstableApi::class)
internal object ClosedCaptions {
    /**
     * What marks the channels offered without a declaration: their
     * initialization data, which every Media3 caption reader copies to the
     * track's format (MPEG-2's `UserDataReader` gives the track a new id;
     * the CEA-608 decoder reads no initialization data).
     */
    private val MARK = "patina-cc".toByteArray()

    /** CC1..CC4: field 1 channels 1 and 2, field 2 channels 1 and 2. */
    val formats: List<Format> =
        (1..4).map {
            Format
                .Builder()
                .setId("patina-cc$it")
                .setSampleMimeType(MimeTypes.APPLICATION_CEA608)
                .setAccessibilityChannel(it)
                .setInitializationData(listOf(MARK))
                .build()
        }

    /** The channel (1..4) of one of [formats], else null. */
    fun offered(format: Format): Int? =
        format.accessibilityChannel.takeIf {
            it in 1..4 &&
                format.sampleMimeType == MimeTypes.APPLICATION_CEA608 &&
                format.initializationData.any { data -> data.contentEquals(MARK) }
        }

    /**
     * The label the `tracks` event gives the text track of [format], or
     * null when it is not listed: an offered channel the video has not
     * carried ([channels]). The stream's own label comes first; a CEA-608
     * track has its channel's otherwise, `CC1`..`CC4` (Media3 decodes CC1
     * when the channel is not given).
     */
    fun textLabel(
        format: Format,
        channels: CaptionChannels?,
    ): String? {
        val channel = offered(format)
        if (channel != null && channels?.carries(channel) != true) return null
        format.label?.let { return it }
        return when (format.sampleMimeType) {
            MimeTypes.APPLICATION_CEA608 -> "CC${format.accessibilityChannel.takeIf { it in 1..4 } ?: 1}"
            MimeTypes.APPLICATION_CEA708 -> format.accessibilityChannel.takeIf { it in 1..63 }?.let { "CEA-708 $it" } ?: ""
            else -> ""
        }
    }
}

/**
 * Which CEA-608 channels the open stream's video has carried. The
 * extractors (on Media3's loading threads) report what they read through a
 * [Reader]; [reset] starts a new stream, and readers made before it no
 * longer count. [found] runs, on the loading thread, the first time each
 * channel is seen.
 */
internal class CaptionChannels(
    private val found: () -> Unit,
) {
    private val lock = Any()
    private var generation = 0

    @Volatile private var seen = 0

    /** Forgets what the previous stream carried. */
    fun reset() {
        synchronized(lock) {
            generation++
            seen = 0
        }
    }

    /** Whether the current stream's video carried caption channel [channel] (1..4). */
    fun carries(channel: Int): Boolean = seen and (1 shl channel) != 0

    /** A reader for the stream open now. */
    fun reader(): Reader = Reader(synchronized(lock) { generation })

    inner class Reader internal constructor(
        private val generation: Int,
    ) {
        private var textServices = 0

        /**
         * One sample of `cc_data` as Media3's caption readers write it: 3
         * bytes per pair (marker bits, `cc_valid`, `cc_type`, then the two
         * caption bytes). A channel counts once a control code of it comes:
         * field 1 (`cc_type` 0) holds CC1 and CC2, field 2 CC3 and CC4, and
         * the control code's first byte says which of the two. Text and
         * field 2's XDS data name no channel; CEA-708 pairs are skipped.
         */
        fun read(
            data: ByteArray,
            offset: Int,
            length: Int,
        ) {
            var i = offset
            val end = minOf(offset + length, data.size) - 2
            while (i < end) {
                val head = data[i].toInt()
                val high = data[i + 1].toInt() and 0xff
                val low = data[i + 2].toInt() and 0xff
                i += 3
                val type = head and 0x03
                if (head and 0x04 == 0 || type > 1) continue
                if (high.countOneBits() % 2 == 0 || low.countOneBits() % 2 == 0) continue
                val first = high and 0x7f
                val second = low and 0x7f
                if (first !in 0x10..0x1f || second !in 0x20..0x7f) continue
                val channel = 1 + 2 * type + if (first and 0x08 != 0) 1 else 0
                val bit = 1 shl channel
                val command = first and 0x17
                if (command == 0x14 || command == 0x15) {
                    when (second) {
                        0x2a, 0x2b -> textServices = textServices or bit
                        0x20, in 0x25..0x27, 0x29, 0x2f -> textServices = textServices and bit.inv()
                    }
                }
                if (textServices and bit == 0) mark(channel)
            }
        }

        private fun mark(channel: Int) {
            val bit = 1 shl channel
            if (seen and bit != 0) return
            synchronized(lock) {
                if (generation != this@CaptionChannels.generation || seen and bit != 0) return
                seen = seen or bit
            }
            found()
        }
    }
}

/** [output] with a tap on the shared caption samples. */
@OptIn(UnstableApi::class)
internal class CaptionExtractorOutput(
    private val output: ExtractorOutput,
    private val reader: CaptionChannels.Reader,
) : ExtractorOutput {
    override fun track(
        id: Int,
        type: Int,
    ): TrackOutput {
        val track = output.track(id, type)
        return if (type == C.TRACK_TYPE_TEXT) CaptionTrackOutput(track, reader) else track
    }

    override fun endTracks() = output.endTracks()

    override fun seekMap(seekMap: SeekMap) = output.seekMap(seekMap)
}

@OptIn(UnstableApi::class)
private class CaptionTrackOutput(
    private val track: TrackOutput,
    private val reader: CaptionChannels.Reader,
) : TrackOutput {
    private var inspect = false

    override fun format(format: Format) {
        // Media3 sends the same A/53 pairs to all four offered tracks.
        // Read them once so text mode follows the actual sample order.
        inspect = ClosedCaptions.offered(format) == 1
        track.format(format)
    }

    override fun durationUs(durationUs: Long) = track.durationUs(durationUs)

    override fun sampleData(
        input: DataReader,
        length: Int,
        allowEndOfInput: Boolean,
        sampleDataPart: Int,
    ): Int = track.sampleData(input, length, allowEndOfInput, sampleDataPart)

    override fun sampleData(
        data: ParsableByteArray,
        length: Int,
        sampleDataPart: Int,
    ) {
        if (inspect && sampleDataPart == TrackOutput.SAMPLE_DATA_PART_MAIN) {
            reader.read(data.data, data.position, length)
        }
        track.sampleData(data, length, sampleDataPart)
    }

    override fun sampleMetadata(
        timeUs: Long,
        flags: Int,
        size: Int,
        offset: Int,
        cryptoData: TrackOutput.CryptoData?,
    ) = track.sampleMetadata(timeUs, flags, size, offset, cryptoData)
}

/** [extractor] with its tracks read for captions ([CaptionExtractorOutput]). */
@OptIn(UnstableApi::class)
private class CaptionExtractor(
    private val extractor: Extractor,
    private val reader: CaptionChannels.Reader,
) : Extractor {
    override fun sniff(input: ExtractorInput) = extractor.sniff(input)

    override fun getSniffFailureDetails() = extractor.sniffFailureDetails

    override fun init(output: ExtractorOutput) = extractor.init(CaptionExtractorOutput(output, reader))

    override fun read(
        input: ExtractorInput,
        seekPosition: PositionHolder,
    ) = extractor.read(input, seekPosition)

    override fun seek(
        position: Long,
        timeUs: Long,
    ) = extractor.seek(position, timeUs)

    override fun release() = extractor.release()

    override fun getUnderlyingImplementation(): Extractor = extractor.underlyingImplementation
}

private const val CAPTION_SERVICE_DESCRIPTOR = 0x86
private const val CAPTION_SERVICE_BYTES = 6

@OptIn(UnstableApi::class)
internal data class DigitalCaptionService(
    val number: Int,
    val language: String,
    val wideAspectRatio: Boolean,
) {
    fun format(): Format =
        Format
            .Builder()
            .setSampleMimeType(MimeTypes.APPLICATION_CEA708)
            .setLanguage(language)
            .setAccessibilityChannel(number)
            .setInitializationData(CodecSpecificDataUtil.buildCea708InitializationData(wideAspectRatio))
            .build()
}

internal data class TsCaptionServices(
    val digital: List<DigitalCaptionService>,
    val offerLegacy: Boolean,
)

/** Reads the ATSC caption service descriptors in a program map's video entry. */
internal fun tsCaptionServices(descriptors: ByteArray): TsCaptionServices {
    val digital = mutableMapOf<Int, DigitalCaptionService>()
    var hasLegacy = false
    var offset = 0
    while (offset + 2 <= descriptors.size) {
        val tag = descriptors[offset].toInt() and 0xff
        val length = descriptors[offset + 1].toInt() and 0xff
        val start = offset + 2
        val end = start + length
        if (end > descriptors.size) break
        offset = end
        if (tag != CAPTION_SERVICE_DESCRIPTOR || length == 0) continue
        val count = descriptors[start].toInt() and 0x1f
        if (count * CAPTION_SERVICE_BYTES > length - 1) continue
        repeat(count) { index ->
            val entry = start + 1 + index * CAPTION_SERVICE_BYTES
            val type = descriptors[entry + 3].toInt()
            if (type and 0x80 == 0) {
                hasLegacy = true
            } else {
                val number = type and 0x3f
                if (number != 0 && number !in digital) {
                    digital[number] =
                        DigitalCaptionService(
                            number,
                            String(descriptors, entry, 3, Charsets.US_ASCII),
                            descriptors[entry + 4].toInt() and 0x40 != 0,
                        )
                }
            }
        }
    }
    return TsCaptionServices(digital.values.toList(), hasLegacy || digital.isEmpty())
}

/**
 * Preserves declared CEA-708 services. Legacy declarations name a field
 * rather than a CEA-608 channel, so keep detecting CC1–CC4 from the samples
 * for legacy and undeclared streams.
 */
@OptIn(UnstableApi::class)
internal class CaptionTsPayloadReaderFactory : TsPayloadReader.Factory {
    private val fallback = readers(ClosedCaptions.formats)

    override fun createInitialPayloadReaders() = fallback.createInitialPayloadReaders()

    override fun createPayloadReader(
        streamType: Int,
        esInfo: TsPayloadReader.EsInfo,
    ): TsPayloadReader? {
        val factory =
            when (streamType) {
                TsExtractor.TS_STREAM_TYPE_DC2_H262,
                TsExtractor.TS_STREAM_TYPE_H262,
                TsExtractor.TS_STREAM_TYPE_H263,
                TsExtractor.TS_STREAM_TYPE_H264,
                TsExtractor.TS_STREAM_TYPE_H265,
                -> captionReaders(esInfo.descriptorBytes)
                else -> fallback
            }
        return factory.createPayloadReader(streamType, esInfo)
    }

    private fun captionReaders(descriptors: ByteArray): DefaultTsPayloadReaderFactory {
        val services = tsCaptionServices(descriptors)
        if (services.digital.isEmpty()) return fallback
        val digital = services.digital.map(DigitalCaptionService::format)
        return readers(if (services.offerLegacy) digital + ClosedCaptions.formats else digital)
    }

    private companion object {
        fun readers(formats: List<Format>) =
            DefaultTsPayloadReaderFactory(
                DefaultTsPayloadReaderFactory.FLAG_OVERRIDE_CAPTION_DESCRIPTORS,
                formats,
            )
    }
}

/** Uses Media3's progressive extractor order with a caption-aware TS reader. */
@OptIn(UnstableApi::class, ExperimentalApi::class)
internal class CaptionExtractorsFactory(
    private val channels: CaptionChannels,
) : ExtractorsFactory {
    private val base = DefaultExtractorsFactory()
    private var subtitleParserFactory: SubtitleParser.Factory = DefaultSubtitleParserFactory()
    private var transcodeText = true

    @Synchronized
    override fun createExtractors(): Array<Extractor> = wrap(base.createExtractors())

    @Synchronized
    override fun createExtractors(
        uri: Uri,
        responseHeaders: Map<String, List<String>>,
    ): Array<Extractor> = wrap(base.createExtractors(uri, responseHeaders))

    private fun wrap(extractors: Array<Extractor>): Array<Extractor> {
        val reader = channels.reader()
        return Array(extractors.size) {
            val extractor = extractors[it]
            if (extractor.underlyingImplementation is TsExtractor) {
                val ts =
                    TsExtractor(
                        TsExtractor.MODE_SINGLE_PMT,
                        if (transcodeText) 0 else TsExtractor.FLAG_EMIT_RAW_SUBTITLE_DATA,
                        subtitleParserFactory,
                        TimestampAdjuster(0),
                        CaptionTsPayloadReaderFactory(),
                        TsExtractor.DEFAULT_TIMESTAMP_SEARCH_BYTES,
                    )
                CaptionExtractor(ts, reader)
            } else {
                extractor
            }
        }
    }

    @Deprecated("Media3's own deprecation")
    @Suppress("DEPRECATION")
    @Synchronized
    override fun experimentalSetTextTrackTranscodingEnabled(enabled: Boolean) =
        apply {
            transcodeText = enabled
            base.experimentalSetTextTrackTranscodingEnabled(enabled)
        }

    @Synchronized
    override fun setSubtitleParserFactory(factory: SubtitleParser.Factory) =
        apply {
            subtitleParserFactory = factory
            base.setSubtitleParserFactory(factory)
        }

    override fun experimentalSetCodecsToParseWithinGopSampleDependencies(codecs: Int) =
        apply { base.experimentalSetCodecsToParseWithinGopSampleDependencies(codecs) }

    override fun setParseHagcMetadata(parse: Boolean) = apply { base.setParseHagcMetadata(parse) }
}

/**
 * Media3's HLS extractors, with segments of a playlist that declares no
 * closed captions offering CC1..CC4 (Media3 offers one undeclared channel)
 * and reporting which ones the video carries. Declared renditions, and
 * `CLOSED-CAPTIONS=NONE`, pass unchanged.
 */
@OptIn(UnstableApi::class, ExperimentalApi::class)
internal class CaptionHlsExtractorFactory(
    private val channels: CaptionChannels,
    private val base: HlsExtractorFactory,
) : HlsExtractorFactory {
    override fun createExtractor(
        uri: Uri,
        format: Format,
        muxedCaptionFormats: List<Format>?,
        timestampAdjuster: TimestampAdjuster,
        responseHeaders: Map<String, List<String>>,
        sniffingExtractorInput: ExtractorInput,
        playerId: PlayerId,
    ): HlsMediaChunkExtractor {
        val extractor =
            base.createExtractor(
                uri,
                format,
                muxedCaptionFormats ?: ClosedCaptions.formats,
                timestampAdjuster,
                responseHeaders,
                sniffingExtractorInput,
                playerId,
            )
        return CaptionChunkExtractor(extractor, channels.reader())
    }

    override fun setSubtitleParserFactory(factory: SubtitleParser.Factory) = apply { base.setSubtitleParserFactory(factory) }

    override fun experimentalParseSubtitlesDuringExtraction(parse: Boolean) =
        apply { base.experimentalParseSubtitlesDuringExtraction(parse) }

    override fun experimentalSetCodecsToParseWithinGopSampleDependencies(codecs: Int) =
        apply { base.experimentalSetCodecsToParseWithinGopSampleDependencies(codecs) }

    override fun getOutputTextFormat(sourceFormat: Format): Format = base.getOutputTextFormat(sourceFormat)
}

@OptIn(UnstableApi::class)
private class CaptionChunkExtractor(
    private val extractor: HlsMediaChunkExtractor,
    private val reader: CaptionChannels.Reader,
) : HlsMediaChunkExtractor {
    override fun init(extractorOutput: ExtractorOutput) = extractor.init(CaptionExtractorOutput(extractorOutput, reader))

    override fun read(extractorInput: ExtractorInput) = extractor.read(extractorInput)

    override fun isPackedAudioExtractor() = extractor.isPackedAudioExtractor

    override fun isReusable() = extractor.isReusable

    override fun recreate(): HlsMediaChunkExtractor = CaptionChunkExtractor(extractor.recreate(), reader)

    override fun onTruncatedSegmentParsed() = extractor.onTruncatedSegmentParsed()
}
