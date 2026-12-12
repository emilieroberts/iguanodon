// Copyright 2026 Emilie Roberts
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.
//
// SPDX-License-Identifier: Apache-2.0

import com.android.build.api.dsl.KotlinMultiplatformAndroidLibraryTarget
import org.gradle.api.plugins.ExtensionAware
import java.io.File

plugins {
    alias(libs.plugins.kotlinMultiplatform)
    alias(libs.plugins.composeMultiplatform)
    alias(libs.plugins.composeCompiler)
}

val hasAndroidSdk = System.getenv("ANDROID_HOME")?.let { File(it).exists() } == true ||
    System.getenv("ANDROID_SDK_ROOT")?.let { File(it).exists() } == true ||
    File(System.getProperty("user.home"), "Android/Sdk").exists()

if (hasAndroidSdk) {
    apply(plugin = "com.android.kotlin.multiplatform.library")
}

kotlin {
    if (hasAndroidSdk) {
        (this as ExtensionAware).extensions.configure<KotlinMultiplatformAndroidLibraryTarget> {
            namespace = "iguanodon.compose"
            compileSdk {
                version = release(37)
            }
            minSdk = 26
            compilerOptions {
                jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
            }
        }
    }
    jvm("desktop") {
        compilerOptions {
            jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
        }
    }
    js(IR) {
        browser()
    }

    sourceSets {
        val commonMain = getByName("commonMain") {
            dependencies {
                // Pure Compose Runtime ONLY — zero dependency on compose-ui, compose-foundation, or compose-material3!
                api(compose.runtime)
                api(libs.kotlinx.coroutines.core)
                api(libs.kotlinx.serialization.json)
            }
        }
        val jvmAndAndroidMain = create("jvmAndAndroidMain") {
            dependsOn(commonMain)
        }
        if (hasAndroidSdk) {
            getByName("androidMain") {
                dependsOn(jvmAndAndroidMain)
                dependencies {
                    implementation(libs.kotlinx.coroutines.android)
                }
            }
        }
        getByName("desktopMain") {
            dependsOn(jvmAndAndroidMain)
            dependencies {
                implementation(libs.kotlinx.coroutines.swing)
            }
        }
        getByName("desktopTest") {
            dependencies {
                implementation(kotlin("test"))
            }
        }
        getByName("jsMain") {
            dependsOn(commonMain)
        }
    }
}

tasks.withType<Test>().configureEach {
    val rootRepo = project.rootDir.parentFile
    systemProperty(
        "java.library.path",
        "${rootRepo.resolve("target/release").absolutePath}:${rootRepo.resolve("target/debug").absolutePath}",
    )
}
