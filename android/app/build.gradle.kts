import java.util.Properties

plugins {
    id("com.android.application")
}

android {
    namespace = "com.crocz.loadtune"
    compileSdk = 36
    buildToolsVersion = "36.1.0"

    defaultConfig {
        applicationId = "com.crocbyte.loadtune"
        // Android 10 is the first version that can capture other apps' playback.
        minSdk = 29
        targetSdk = 36
        versionCode = 1
        versionName = "1.0.0"
    }

    // The release key stays outside the project: keystore.properties (not shared) says where it is.
    val keys = rootProject.file("keystore.properties")
    if (keys.exists()) {
        val k = Properties().apply { keys.inputStream().use { load(it) } }
        signingConfigs.create("release") {
            storeFile = file(k.getProperty("storeFile"))
            storePassword = k.getProperty("storePassword")
            keyAlias = k.getProperty("keyAlias")
            keyPassword = k.getProperty("keyPassword")
        }
    }

    buildTypes {
        release {
            signingConfig = signingConfigs.findByName("release")
            isShrinkResources = true
            isMinifyEnabled = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

dependencies {
    // Unit tests only (app/src/test); nothing is added to the app.
    testImplementation("junit:junit:4.13.2")
}
