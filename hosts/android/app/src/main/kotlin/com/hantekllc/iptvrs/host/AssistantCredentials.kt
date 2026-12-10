package com.hantekllc.iptvrs.host

import android.content.Context

/** One dedicated credential, under a separate Keystore key, outside backups. */
internal object AssistantCredentials {
    private const val KEY = "model-api-key"
    private val records = WrappedCredentials("iptv-rs.assistant.v1", "assistant-v1", 1024)

    @Volatile private var application: Context? = null

    @JvmStatic private external fun initialize()

    fun attach(context: Context) {
        application = context.applicationContext
        initialize()
    }

    @JvmStatic fun load(): ByteArray = records.load(checkNotNull(application), KEY)

    @JvmStatic fun save(bytes: ByteArray) = records.save(checkNotNull(application), KEY, bytes)

    @JvmStatic fun forget() = records.forget(checkNotNull(application), KEY)
}
