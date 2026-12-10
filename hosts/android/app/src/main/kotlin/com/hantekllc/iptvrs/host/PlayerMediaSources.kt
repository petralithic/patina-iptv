package com.hantekllc.iptvrs.host

import android.content.Context
import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.Format
import androidx.media3.common.MediaItem
import androidx.media3.common.util.ExperimentalApi
import androidx.media3.common.util.UnstableApi
import androidx.media3.common.util.Util
import androidx.media3.datasource.DataSource
import androidx.media3.exoplayer.drm.DrmSessionManagerProvider
import androidx.media3.exoplayer.hls.DefaultHlsExtractorFactory
import androidx.media3.exoplayer.hls.HlsMediaSource
import androidx.media3.exoplayer.hls.playlist.DefaultHlsPlaylistParserFactory
import androidx.media3.exoplayer.hls.playlist.HlsMediaPlaylist
import androidx.media3.exoplayer.hls.playlist.HlsMultivariantPlaylist
import androidx.media3.exoplayer.hls.playlist.HlsPlaylist
import androidx.media3.exoplayer.hls.playlist.HlsPlaylistParserFactory
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.source.MediaSource
import androidx.media3.exoplayer.upstream.CmcdConfiguration
import androidx.media3.exoplayer.upstream.LoadErrorHandlingPolicy
import androidx.media3.exoplayer.upstream.ParsingLoadable
import androidx.media3.exoplayer.util.ReleasableExecutor
import androidx.media3.extractor.text.SubtitleParser
import com.google.common.base.Supplier
import java.io.ByteArrayInputStream
import java.io.InputStream

/**
 * [PlayerComponent]'s media sources: Media3's [DefaultMediaSourceFactory],
 * except that HLS goes through an [HlsMediaSource.Factory] whose
 * multivariant playlists come without content steering
 * ([SteeringFreePlaylistParserFactory]).
 *
 * Every setting reaches both factories alike (each setter here forwards
 * to both), so HLS loads as the default factory would load it. The
 * default factory's own extras for an item (side-loaded subtitles,
 * clipping, ads, factory-wide live offsets) are not used by this player.
 *
 * Both read MPEG-TS and HLS for closed captions nothing declares
 * ([ClosedCaptions]), reporting the channels they find to [captions].
 */
@OptIn(UnstableApi::class, ExperimentalApi::class)
internal class PlayerMediaSources(
    context: Context,
    dataSource: DataSource.Factory,
    captions: CaptionChannels,
) : MediaSource.Factory {
    private val other =
        DefaultMediaSourceFactory(context, CaptionExtractorsFactory(captions)).setDataSourceFactory(dataSource)
    private val hls =
        HlsMediaSource
            .Factory(dataSource)
            .setExtractorFactory(CaptionHlsExtractorFactory(captions, DefaultHlsExtractorFactory()))
            .setPlaylistParserFactory(SteeringFreePlaylistParserFactory())
    private val both: List<MediaSource.Factory> = listOf(other, hls)

    override fun setDrmSessionManagerProvider(provider: DrmSessionManagerProvider) =
        apply { both.forEach { it.setDrmSessionManagerProvider(provider) } }

    override fun setLoadErrorHandlingPolicy(policy: LoadErrorHandlingPolicy) =
        apply { both.forEach { it.setLoadErrorHandlingPolicy(policy) } }

    override fun setCmcdConfigurationFactory(factory: CmcdConfiguration.Factory) =
        apply { both.forEach { it.setCmcdConfigurationFactory(factory) } }

    override fun setSubtitleParserFactory(factory: SubtitleParser.Factory) = apply { both.forEach { it.setSubtitleParserFactory(factory) } }

    @Deprecated("Media3's own deprecation")
    @Suppress("DEPRECATION")
    override fun experimentalParseSubtitlesDuringExtraction(parse: Boolean) =
        apply { both.forEach { it.experimentalParseSubtitlesDuringExtraction(parse) } }

    override fun experimentalSetCodecsToParseWithinGopSampleDependencies(codecs: Int) =
        apply { both.forEach { it.experimentalSetCodecsToParseWithinGopSampleDependencies(codecs) } }

    override fun setDownloadExecutor(executor: Supplier<ReleasableExecutor>) = apply { both.forEach { it.setDownloadExecutor(executor) } }

    override fun getSupportedTypes(): IntArray = other.supportedTypes

    override fun createMediaSource(mediaItem: MediaItem): MediaSource {
        val local = mediaItem.localConfiguration
        val type = local?.let { Util.inferContentTypeForUriAndMimeType(it.uri, it.mimeType) }
        return if (type == C.CONTENT_TYPE_HLS) {
            hls.createMediaSource(mediaItem)
        } else {
            other.createMediaSource(mediaItem)
        }
    }
}

/**
 * Media3's HLS playlist parsers, returning a multivariant playlist without
 * content steering: no steering server and no variant pathway IDs, as
 * Media3 1.5 read every playlist. Since 1.11 Media3 steers between
 * pathways itself; a steering manifest's pathway clones name hosts other
 * than the playback relay ([RelayGuard] refuses those loads), and variants
 * that differ only in their address on one pathway refuse the playlist.
 * A multivariant playlist that declares no closed captions offers CC1..CC4
 * instead ([withCaptionChannels]). Media playlists pass unchanged.
 */
@OptIn(UnstableApi::class)
internal class SteeringFreePlaylistParserFactory(
    private val base: HlsPlaylistParserFactory = DefaultHlsPlaylistParserFactory(),
) : HlsPlaylistParserFactory {
    override fun createPlaylistParser(): ParsingLoadable.Parser<HlsPlaylist> = strip(base.createPlaylistParser())

    override fun createPlaylistParser(
        multivariantPlaylist: HlsMultivariantPlaylist,
        previousMediaPlaylist: HlsMediaPlaylist?,
    ): ParsingLoadable.Parser<HlsPlaylist> = strip(base.createPlaylistParser(multivariantPlaylist, previousMediaPlaylist))

    private fun strip(parser: ParsingLoadable.Parser<HlsPlaylist>) =
        ParsingLoadable.Parser<HlsPlaylist> { uri, input ->
            when (val playlist = parser.parse(uri, withoutSteeringTags(input))) {
                is HlsMultivariantPlaylist -> withCaptionChannels(withoutSteering(playlist))
                else -> playlist
            }
        }

    companion object {
        private const val STEERING_TAG = "#EXT-X-CONTENT-STEERING"

        /** Line by line, as Media3 reads it: `\n`, `\r\n` or a lone `\r` ends a line. */
        private val STEERING_LINE = Regex("""(?m)^[ \t]*#EXT-X-CONTENT-STEERING.*$""")

        /**
         * `input` without its steering tags, which Media3 1.11 refuses when
         * malformed or repeated (1.5 ignored them). Playlists are small: the
         * relay caps them.
         */
        fun withoutSteeringTags(input: InputStream): InputStream {
            val bytes = input.readBytes()
            val text = String(bytes, Charsets.UTF_8)
            if (!text.contains(STEERING_TAG)) return ByteArrayInputStream(bytes)
            return ByteArrayInputStream(text.replace(STEERING_LINE, "").toByteArray(Charsets.UTF_8))
        }

        /**
         * [playlist] offering the caption channels CC1..CC4
         * ([ClosedCaptions.formats]) when it declares no closed captions:
         * neither a `CLOSED-CAPTIONS` rendition nor `CLOSED-CAPTIONS=NONE`.
         * With `CODECS` on its variants Media3 prepares the tracks from the
         * playlist alone (chunkless preparation), so channels only its
         * segments' extractor offered would never become tracks.
         */
        fun withCaptionChannels(playlist: HlsMultivariantPlaylist): HlsMultivariantPlaylist =
            if (playlist.muxedCaptionFormats != null) {
                playlist
            } else {
                copy(playlist, playlist.variants, ClosedCaptions.formats, playlist.contentSteeringInfo)
            }

        fun withoutSteering(playlist: HlsMultivariantPlaylist): HlsMultivariantPlaylist {
            if (playlist.contentSteeringInfo == null && playlist.variants.all { it.pathwayId == null }) {
                return playlist
            }
            val variants =
                playlist.variants.map {
                    HlsMultivariantPlaylist.Variant(
                        it.url,
                        it.format,
                        it.videoGroupId,
                        it.audioGroupId,
                        it.subtitleGroupId,
                        it.captionGroupId,
                        // pathwayId
                        null,
                        it.stableVariantId,
                    )
                }
            return copy(playlist, variants, playlist.muxedCaptionFormats, contentSteeringInfo = null)
        }

        private fun copy(
            playlist: HlsMultivariantPlaylist,
            variants: List<HlsMultivariantPlaylist.Variant>,
            muxedCaptionFormats: List<Format>?,
            contentSteeringInfo: HlsMultivariantPlaylist.ContentSteeringInfo?,
        ) = HlsMultivariantPlaylist(
            playlist.baseUri,
            playlist.tags,
            variants,
            playlist.videos,
            playlist.audios,
            playlist.subtitles,
            playlist.closedCaptions,
            playlist.muxedAudioFormat,
            muxedCaptionFormats,
            playlist.hasIndependentSegments,
            playlist.variableDefinitions,
            playlist.sessionKeyDrmInitData,
            contentSteeringInfo,
        )
    }
}
