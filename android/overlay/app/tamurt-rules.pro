# Tamurt's Kotlin classes are called from Rust through JNI (src/android.rs) or from
# the manifest. R8 sees neither, so without these rules a release build removes or
# renames them: links and sign-in pages would not open and notifications would not show.
-keep class com.mrblizo.tamurt.Native { *; }
-keep class com.mrblizo.tamurt.Notifier { *; }
-keep class com.mrblizo.tamurt.KeyVault { *; }
-keep class com.mrblizo.tamurt.MailService { *; }
