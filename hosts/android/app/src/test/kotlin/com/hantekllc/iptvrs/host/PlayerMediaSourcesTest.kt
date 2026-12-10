package com.hantekllc.iptvrs.host

import androidx.media3.common.Format
import androidx.media3.common.MimeTypes
import androidx.media3.exoplayer.hls.playlist.HlsMultivariantPlaylist
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Test

class PlayerMediaSourcesTest {
    private fun stripped(text: String) =
        String(
            SteeringFreePlaylistParserFactory
                .withoutSteeringTags(text.byteInputStream())
                .readBytes(),
        )

    @Test
    fun steeringTagsAreDroppedWhateverEndsTheirLine() {
        val variant = "#EXT-X-STREAM-INF:BANDWIDTH=1,PATHWAY-ID=\"a\""
        for (eol in listOf("\n", "\r\n", "\r")) {
            val playlist =
                listOf(
                    "#EXTM3U",
                    "#EXT-X-CONTENT-STEERING:SERVER-URI=\"s.json\",PATHWAY-ID=\"a\"",
                    // Repeated and malformed: Media3 1.11 refuses both.
                    "  #EXT-X-CONTENT-STEERING:PATHWAY-ID=\"b\"",
                    variant,
                    "a.m3u8",
                ).joinToString(eol, postfix = eol)
            val lines = stripped(playlist).split(eol).filter { it.isNotBlank() }
            assertEquals(listOf("#EXTM3U", variant, "a.m3u8"), lines)
        }
    }

    @Test
    fun aPlaylistWithoutSteeringPassesByteForByte() {
        val bytes = "#EXTM3U\r\n#EXT-X-STREAM-INF:BANDWIDTH=1\r\na.m3u8\n".toByteArray() + byteArrayOf(0xff.toByte())
        val out = SteeringFreePlaylistParserFactory.withoutSteeringTags(bytes.inputStream()).readBytes()
        assertArrayEquals(bytes, out)
    }

    private fun multivariant(muxedCaptionFormats: List<Format>?) =
        HlsMultivariantPlaylist(
            "",
            emptyList(),
            emptyList(),
            emptyList(),
            emptyList(),
            emptyList(),
            emptyList(),
            null,
            muxedCaptionFormats,
            false,
            emptyMap(),
            emptyList(),
            null,
        )

    @Test
    fun aMultivariantPlaylistWithoutCaptionDeclarationsOffersTheChannels() {
        // Media3 prepares a playlist with CODECS from the playlist alone: the
        // channels must be in it, not only in its segments' extractor.
        val undeclared = SteeringFreePlaylistParserFactory.withCaptionChannels(multivariant(null))
        assertEquals(ClosedCaptions.formats, undeclared.muxedCaptionFormats)

        // CLOSED-CAPTIONS=NONE, and declared renditions, stay as they are.
        val none = multivariant(emptyList())
        assertSame(none, SteeringFreePlaylistParserFactory.withCaptionChannels(none))
        val rendition =
            Format
                .Builder()
                .setSampleMimeType(MimeTypes.APPLICATION_CEA608)
                .setAccessibilityChannel(1)
                .build()
        val declared = multivariant(listOf(rendition))
        assertSame(declared, SteeringFreePlaylistParserFactory.withCaptionChannels(declared))
    }
}
