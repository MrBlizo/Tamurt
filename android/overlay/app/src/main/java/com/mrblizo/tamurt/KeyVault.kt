package com.mrblizo.tamurt

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * The data key for Tamurt's saved passwords and sign-in tokens: 32 random bytes,
 * stored only encrypted by an AES key that lives in the Android Keystore and
 * never leaves it. Uninstalling Tamurt removes both.
 */
object KeyVault {
  private const val ALIAS = "tamurt-data"
  private const val PREFS = "tamurt.keys"

  private fun keyStore(): KeyStore = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }

  private fun wrappingKey(): SecretKey {
    (keyStore().getKey(ALIAS, null) as? SecretKey)?.let { return it }
    val spec = KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
      .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
      .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
      .setKeySize(256)
      .build()
    val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
    gen.init(spec)
    return gen.generateKey()
  }

  fun dataKey(context: Context): ByteArray {
    val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
    val sealed = prefs.getString("key", null)
    val iv = prefs.getString("iv", null)
    if (sealed != null && iv != null) {
      try {
        val c = Cipher.getInstance("AES/GCM/NoPadding")
        c.init(Cipher.DECRYPT_MODE, wrappingKey(), GCMParameterSpec(128, Base64.decode(iv, Base64.NO_WRAP)))
        return c.doFinal(Base64.decode(sealed, Base64.NO_WRAP))
      } catch (e: Exception) {
        // The Keystore lost its key (rare: restored backup, new phone). Saved
        // passwords can't be read any more; accounts will ask to sign in again.
      }
    }
    val key = ByteArray(32).also { SecureRandom().nextBytes(it) }
    val c = Cipher.getInstance("AES/GCM/NoPadding")
    c.init(Cipher.ENCRYPT_MODE, wrappingKey())
    prefs.edit()
      .putString("key", Base64.encodeToString(c.doFinal(key), Base64.NO_WRAP))
      .putString("iv", Base64.encodeToString(c.iv, Base64.NO_WRAP))
      .apply()
    return key
  }
}
