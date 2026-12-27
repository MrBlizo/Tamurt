# Tamurt's Kotlin classes are called from Rust through JNI (src/android.rs) or from
# the manifest. R8 sees neither, so without these rules a release build removes or
# renames them: links and sign-in pages would not open and notifications would not show.
-keep class com.mrblizo.tamurt.Native { *; }
-keep class com.mrblizo.tamurt.Notifier { *; }
-keep class com.mrblizo.tamurt.Widgets { *; }
-keep class com.mrblizo.tamurt.KeyVault { *; }
-keep class com.mrblizo.tamurt.MailWorker { *; }
-keep class com.mrblizo.tamurt.MailService { *; }

# WorkManager (the background mail check) opens its own Room database by class name:
# Room looks for WorkDatabase_Impl next to WorkDatabase. If R8 renames either one the
# app crashes as it starts ("Failed to create an instance of class ...WorkDatabase").
-keep class androidx.work.impl.** { *; }
-keep class * extends androidx.room.RoomDatabase { *; }
-keep class * extends androidx.work.ListenableWorker { <init>(android.content.Context, androidx.work.WorkerParameters); }
-keep class * implements androidx.startup.Initializer { <init>(); }
# the fingerprint prompt's fragment is restored by class name
-keep class androidx.biometric.** { *; }
