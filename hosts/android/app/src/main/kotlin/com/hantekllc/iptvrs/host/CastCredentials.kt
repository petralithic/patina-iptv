package com.hantekllc.iptvrs.host

import android.content.Context
import java.io.InputStream

/** Receiver credentials stay in no-backup storage under an application-owned Keystore key. */
internal object CastCredentials {
    internal const val MAX_CREDENTIAL_SIZE = 4096
    internal const val MAX_SEALED_SIZE = MAX_CREDENTIAL_SIZE + 12 + 16
    private val records = WrappedCredentials("iptv-rs.airplay.v1", "airplay-v1", MAX_CREDENTIAL_SIZE)

    fun load(
        context: Context,
        key: String,
    ) = records.load(context, key)

    fun save(
        context: Context,
        key: String,
        credential: ByteArray,
    ) = records.save(context, key, credential)

    fun forget(
        context: Context,
        key: String,
    ) = records.forget(context, key)

    internal fun readSealed(input: InputStream) = records.readSealed(input)
}
