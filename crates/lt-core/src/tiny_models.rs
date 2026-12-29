//! TinyASR model files: which language lives in which file, and the pinned, checksummed downloads.

use std::io::Read;
use std::path::{Path, PathBuf};

use futures_util::StreamExt;
use serde::Serialize;
use sha2::{Digest, Sha256};

/// Upstream commit the library in `vendor/tinyasr` and these model files come from.
const COMMIT: &str = "8bdecc4d2bdd3eb53f3c7961372f8b102ea86dd0";

/// Catalogue name of the TinyASR engine.
pub const NAME: &str = "tinyasr";

pub const VAD: &str = "silero_vad.onnx";
pub const LID: &str = "tinylid.bin";

struct ModelFile {
    name: &'static str,
    /// Download size (gzip).
    gz_bytes: u64,
    /// Of the .gz file.
    sha256: &'static str,
}

const FILES: &[ModelFile] = &[
    ModelFile { name: "silero_vad.onnx", gz_bytes: 1936861, sha256: "4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13" },
    ModelFile { name: "tinylid.bin", gz_bytes: 3878012, sha256: "3c5a84e8ef21c8245f07a9fe1f3ea2c0bf1366b2a2db7ecc26668d491ecf8e79" },
    ModelFile { name: "am.tzf", gz_bytes: 36730123, sha256: "51a75b6df8bdc1b1d220015c5a9849499dfe63b8e1c59b7e9d4fa5777f6bb827" },
    ModelFile { name: "ar.tzf", gz_bytes: 31288207, sha256: "5fe1ead077de58c3ad899b9ca8f25bf64797872ca8f8a380d41a8ed927e8cbb4" },
    ModelFile { name: "be.tzf", gz_bytes: 36771925, sha256: "550c75a2e67f7d9a8f9a294a30d174ea3d4e6823035ce7905581f034c406f744" },
    ModelFile { name: "bg-sr-hr-bs-sl-mk.tzf", gz_bytes: 36792926, sha256: "633afa5ce0d5f8395bf340c40d74135e8c688e9039d7a29b2f3793ceb1fe55a9" },
    ModelFile { name: "bn.tzf", gz_bytes: 35834382, sha256: "acf676cdf33b97072f83224a5af7af105f1a4d86d7e448b6a4afc5d387cba791" },
    ModelFile { name: "el.tzf", gz_bytes: 35845004, sha256: "d3f8672c1908d2bcc34c92ee33b32ea89deea0c0e94559b923d5b4a7f3cc2361" },
    ModelFile { name: "en-ru-uk.tzf", gz_bytes: 33400935, sha256: "5215d4e6c90b9c119f1267862d83833ba5b6ea9c28c5df4ebefe4265e26f2f53" },
    ModelFile { name: "fa.tzf", gz_bytes: 35815700, sha256: "aaec798b1752cac92070a21f76ade1eb5773d118990345006f92891978a81514" },
    ModelFile { name: "fr-de.tzf", gz_bytes: 32274593, sha256: "bad824503ae2250abab9004e36e863746e540209e01200a2294314e185a6b226" },
    ModelFile { name: "gu-bn-pa-si-or-as.tzf", gz_bytes: 38290793, sha256: "5199fb8981ed019731d7baa1b078043607814b9c10ee76f0ef741a4583d9c83d" },
    ModelFile { name: "he.tzf", gz_bytes: 37799563, sha256: "dcda824d137c690816796803af6dfccaab82beb3a1d9387e446803b12aa2d365" },
    ModelFile { name: "hi-mr-ur.tzf", gz_bytes: 31845599, sha256: "5f537351717b1770462a9d5b5c073e02a8f861b7610afcf517f7b7127cff3840" },
    ModelFile { name: "hu-fi-et.tzf", gz_bytes: 37774766, sha256: "1a9748a89206e1dd0d34111d36e9c26e6ce81118da9258287601adcaaebca353" },
    ModelFile { name: "id-ms.tzf", gz_bytes: 31307751, sha256: "6182c427226c7ac59e92690fb86cde8414eba8ecb41af1d048bfb19d0e552756" },
    ModelFile { name: "ja.tzf", gz_bytes: 38764152, sha256: "a45ae9ceefd835f445129186d305162ee40a2c7603b2c8bd762e4a51cbb303d7" },
    ModelFile { name: "ka-hy.tzf", gz_bytes: 36813389, sha256: "28977ea8f4dae34968e1bc8f717dc8c34773fdbad97e5991c4fa369e22e5d73b" },
    ModelFile { name: "kk-ky.tzf", gz_bytes: 37766871, sha256: "8cebf29c2f128fbbeed46a93681f47303dc80d0418a723671ba56fe2c2da1f06" },
    ModelFile { name: "ko.tzf", gz_bytes: 37771646, sha256: "90628502ceb88b0d06f7d47a0d01f2a2c5be7ff5df940050c8a58837396a24f0" },
    ModelFile { name: "ku.tzf", gz_bytes: 36787172, sha256: "9036cad19914bbdef6e57e75632c397bfea8a38fa2c247ac07098deb73e4b04a" },
    ModelFile { name: "lt-lv.tzf", gz_bytes: 36807639, sha256: "908d833e27a77289c20ff114b9567e45836d33eb7b79af037df649906b7d6991" },
    ModelFile { name: "mn.tzf", gz_bytes: 36715471, sha256: "4ad0c074a4996f2e7de27a96504b5967fb53dc218b1c701c7c7b34d87f50f295" },
    ModelFile { name: "my.tzf", gz_bytes: 35838550, sha256: "d0deec7b8c745e5f66424c3b98e745d300b0c5f881372a040216dfcbdffda7ce" },
    ModelFile { name: "nl-sv-no-da-is-af.tzf", gz_bytes: 38278216, sha256: "f3953e13b986071c11fc333ae6d9ca973fc0a67e9364fb5203e4ac7082e8d234" },
    ModelFile { name: "pl-cs-sk.tzf", gz_bytes: 31813790, sha256: "571550b959e5214de3d8426db75cf108eda63bb532795200c32f0838fbb91849" },
    ModelFile { name: "ro-sq.tzf", gz_bytes: 36809390, sha256: "3ded1e7a2330cf38ebabbf1521d90f91ab6f3c32fbf01be009910fc190546d91" },
    ModelFile { name: "ta-te-kn-ml.tzf", gz_bytes: 38749394, sha256: "650a602c38c3472f0edc7aed79419fa059dc1b8887dc2e49e2333503add04853" },
    ModelFile { name: "tg.tzf", gz_bytes: 36742404, sha256: "33eaf337b15c98673606e8865be06aa5847c329aed16fd623ac80cdf46592785" },
    ModelFile { name: "th-lo.tzf", gz_bytes: 36804890, sha256: "eb8454822468b5d6b84846cd51ad92b1714278d435cefb818f8b43de68916e5c" },
    ModelFile { name: "tk.tzf", gz_bytes: 36778359, sha256: "17c8a03f92f6a80f3d20536fea81b685b8fe801f7b2226c767cf0f27fb27c967" },
    ModelFile { name: "tr-az.tzf", gz_bytes: 31313514, sha256: "84120b4649fa4d0d44888ef149d03cac9e4cdfd895d3dd17739f07cc63c85f67" },
    ModelFile { name: "tt-ba.tzf", gz_bytes: 37754690, sha256: "ef115fb5378a2dfed47504c39383fb64a57561fdc417044e1732a2959b7feb7c" },
    ModelFile { name: "uz.tzf", gz_bytes: 34192850, sha256: "525696fb30a35ca5adb5615faec55553f451b9c2aa5401b33fa15bec2ae833b6" },
    ModelFile { name: "vi.tzf", gz_bytes: 36794081, sha256: "3181dd5e2382c447fb09e204b90dd43f5cf93d44dab32ee20bb2b162cee139bb" },
    ModelFile { name: "yue.tzf", gz_bytes: 39728127, sha256: "8e7cce5aed5c546930259bb7f0eb5073b72194c2a403775b5b30e00c32fec29e" },
    ModelFile { name: "zh.tzf", gz_bytes: 37248441, sha256: "5c381dab6ed388ac485c957835e3fe0d67edaebf00c98163b0666dabab478eea" },
    ModelFile { name: "en-es-it-pt.tzf", gz_bytes: 32201841, sha256: "7f2dcfcf16abd076769291aff538afa48ae08697c1ec69b90c7b9896f28b2e20" },
    ModelFile { name: "en-km.tzf", gz_bytes: 30127841, sha256: "3c967ecf85208ef859f8610084df306b844f01a82f072aeda1413f960774d590" },
];

/// (code the model uses, name, model file). Order is the order shown to the user.
const LANGS: &[(&str, &str, &str)] = &[
    ("en", "English", "en-ru-uk.tzf"),
    ("hi", "Hindi", "hi-mr-ur.tzf"),
    ("hi-Deva", "Hindi (Devanagari only)", "hi-mr-ur.tzf"),
    ("mr", "Marathi", "hi-mr-ur.tzf"),
    ("mr-Deva", "Marathi (Devanagari only)", "hi-mr-ur.tzf"),
    ("ur", "Urdu", "hi-mr-ur.tzf"),
    ("bn", "Bengali", "bn.tzf"),
    ("gu", "Gujarati", "gu-bn-pa-si-or-as.tzf"),
    ("pa", "Punjabi", "gu-bn-pa-si-or-as.tzf"),
    ("or", "Odia", "gu-bn-pa-si-or-as.tzf"),
    ("as", "Assamese", "gu-bn-pa-si-or-as.tzf"),
    ("si", "Sinhala", "gu-bn-pa-si-or-as.tzf"),
    ("ta", "Tamil", "ta-te-kn-ml.tzf"),
    ("te", "Telugu", "ta-te-kn-ml.tzf"),
    ("kn", "Kannada", "ta-te-kn-ml.tzf"),
    ("ml", "Malayalam", "ta-te-kn-ml.tzf"),
    ("af", "Afrikaans", "nl-sv-no-da-is-af.tzf"),
    ("sq", "Albanian", "ro-sq.tzf"),
    ("am", "Amharic", "am.tzf"),
    ("ar", "Arabic", "ar.tzf"),
    ("hy", "Armenian", "ka-hy.tzf"),
    ("az", "Azerbaijani", "tr-az.tzf"),
    ("ba", "Bashkir", "tt-ba.tzf"),
    ("be", "Belarusian", "be.tzf"),
    ("bs", "Bosnian", "bg-sr-hr-bs-sl-mk.tzf"),
    ("bg", "Bulgarian", "bg-sr-hr-bs-sl-mk.tzf"),
    ("my", "Burmese", "my.tzf"),
    ("yue", "Cantonese", "yue.tzf"),
    ("zh-Hans", "Chinese (Simplified)", "zh.tzf"),
    ("zh-Hant", "Chinese (Traditional)", "zh.tzf"),
    ("hr", "Croatian", "bg-sr-hr-bs-sl-mk.tzf"),
    ("cs", "Czech", "pl-cs-sk.tzf"),
    ("da", "Danish", "nl-sv-no-da-is-af.tzf"),
    ("nl", "Dutch", "nl-sv-no-da-is-af.tzf"),
    ("et", "Estonian", "hu-fi-et.tzf"),
    ("fi", "Finnish", "hu-fi-et.tzf"),
    ("fr", "French", "fr-de.tzf"),
    ("ka", "Georgian", "ka-hy.tzf"),
    ("de", "German", "fr-de.tzf"),
    ("el", "Greek", "el.tzf"),
    ("he", "Hebrew", "he.tzf"),
    ("hu", "Hungarian", "hu-fi-et.tzf"),
    ("is", "Icelandic", "nl-sv-no-da-is-af.tzf"),
    ("id", "Indonesian", "id-ms.tzf"),
    ("it", "Italian", "en-es-it-pt.tzf"),
    ("ja", "Japanese", "ja.tzf"),
    ("kk", "Kazakh", "kk-ky.tzf"),
    ("km", "Khmer", "en-km.tzf"),
    ("ko", "Korean", "ko.tzf"),
    ("ku-Kurmanji", "Kurdish (Kurmanji)", "ku.tzf"),
    ("ku-Sorani", "Kurdish (Sorani)", "ku.tzf"),
    ("ky", "Kyrgyz", "kk-ky.tzf"),
    ("lo", "Lao", "th-lo.tzf"),
    ("lv", "Latvian", "lt-lv.tzf"),
    ("lt", "Lithuanian", "lt-lv.tzf"),
    ("mk", "Macedonian", "bg-sr-hr-bs-sl-mk.tzf"),
    ("ms", "Malay", "id-ms.tzf"),
    ("mn", "Mongolian", "mn.tzf"),
    ("no-Bokmål", "Norwegian (Bokmål)", "nl-sv-no-da-is-af.tzf"),
    ("no-Nynorsk", "Norwegian (Nynorsk)", "nl-sv-no-da-is-af.tzf"),
    ("fa", "Persian", "fa.tzf"),
    ("pl", "Polish", "pl-cs-sk.tzf"),
    ("pt", "Portuguese", "en-es-it-pt.tzf"),
    ("ro", "Romanian", "ro-sq.tzf"),
    ("ru", "Russian", "en-ru-uk.tzf"),
    ("sr", "Serbian (Cyrillic)", "bg-sr-hr-bs-sl-mk.tzf"),
    ("sr_latn", "Serbian (Latin)", "bg-sr-hr-bs-sl-mk.tzf"),
    ("sk", "Slovak", "pl-cs-sk.tzf"),
    ("sl", "Slovenian", "bg-sr-hr-bs-sl-mk.tzf"),
    ("es", "Spanish", "en-es-it-pt.tzf"),
    ("sv", "Swedish", "nl-sv-no-da-is-af.tzf"),
    ("tg", "Tajik", "tg.tzf"),
    ("tt", "Tatar", "tt-ba.tzf"),
    ("th", "Thai", "th-lo.tzf"),
    ("tr", "Turkish", "tr-az.tzf"),
    ("tk", "Turkmen", "tk.tzf"),
    ("uk", "Ukrainian", "en-ru-uk.tzf"),
    ("uz-Latn", "Uzbek (Latin)", "uz.tzf"),
    ("uz-Cyrl", "Uzbek (Cyrillic)", "uz.tzf"),
    ("vi", "Vietnamese", "vi.tzf"),
];

/// Languages auto-detection chooses between until the user picks others.
pub fn default_languages() -> Vec<String> {
    vec!["en".into(), "hi".into()]
}

#[derive(Debug, Clone, Serialize)]
pub struct Language {
    pub code: String,
    pub name: String,
    /// Auto-detection may choose it.
    pub enabled: bool,
    /// Its model is on disk.
    pub downloaded: bool,
    /// Languages with the same pack share one download.
    pub pack: String,
}

pub fn dir(models_dir: &Path) -> PathBuf {
    models_dir.join("tinyasr")
}

pub fn languages(models_dir: &Path, enabled: &[String]) -> Vec<Language> {
    LANGS
        .iter()
        .map(|(code, name, file)| Language {
            code: code.to_string(),
            name: name.to_string(),
            enabled: enabled.iter().any(|e| e == code),
            downloaded: dir(models_dir).join(file).is_file(),
            pack: file.trim_end_matches(".tzf").to_string(),
        })
        .collect()
}

/// The model's own spelling of a language code: any case, `-` or `_`; a plain code ("zh") gives its first variant.
pub fn language_code(code: &str) -> Option<&'static str> {
    let norm = |s: &str| s.trim().to_lowercase().replace('_', "-");
    let c = norm(code);
    LANGS
        .iter()
        .find(|l| norm(l.0) == c)
        .or_else(|| LANGS.iter().find(|l| norm(l.0).split('-').next() == Some(c.as_str())))
        .map(|l| l.0)
}

/// Validated, de-duplicated codes; an error names the first unknown one.
pub fn clean_languages<S: AsRef<str>>(codes: &[S]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for c in codes.iter().map(|c| c.as_ref()).filter(|c| !c.trim().is_empty()) {
        let code = language_code(c).ok_or_else(|| format!("TinyASR doesn't support the language '{}'", c.trim()))?;
        if !out.iter().any(|o| o == code) {
            out.push(code.to_string());
        }
    }
    if out.is_empty() {
        return Err("Pick at least one language.".into());
    }
    Ok(out)
}

pub fn language_name(code: &str) -> &str {
    LANGS.iter().find(|l| l.0 == code).map_or(code, |l| l.1)
}

pub fn model_file(code: &str) -> Option<&'static str> {
    LANGS.iter().find(|l| l.0 == code).map(|l| l.2)
}

fn needed(langs: &[String]) -> Vec<&'static ModelFile> {
    let mut names = vec![VAD, LID];
    names.extend(langs.iter().filter_map(|l| model_file(l)));
    FILES.iter().filter(|f| names.contains(&f.name)).collect()
}

/// Everything the given languages need is on disk.
pub fn is_ready(models_dir: &Path, langs: &[String]) -> bool {
    let d = dir(models_dir);
    needed(langs).iter().all(|f| d.join(f.name).is_file())
}

/// Download size in MB for the given languages.
pub fn size_mb(langs: &[String]) -> u32 {
    (needed(langs).iter().map(|f| f.gz_bytes).sum::<u64>() as f64 / 1e6).round() as u32
}

/// Download what the given languages still need. `on_progress(received, total)` covers all files together.
pub async fn download(
    models_dir: &Path,
    langs: &[String],
    mut on_progress: impl FnMut(u64, u64),
) -> Result<PathBuf, String> {
    let d = dir(models_dir);
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    let todo: Vec<_> = needed(langs).into_iter().filter(|f| !d.join(f.name).is_file()).collect();
    let total: u64 = todo.iter().map(|f| f.gz_bytes).sum();
    let client = reqwest::Client::builder()
        .user_agent(concat!("LocalTranscriber/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())?;

    let (mut received, mut last) = (0u64, 0u64);
    for f in todo {
        let url = format!("https://raw.githubusercontent.com/dkaraush/tinyasr/{COMMIT}/models/{}.gz", f.name);
        let resp = client
            .get(&url)
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| format!("Couldn't reach model server: {e}"))?;
        // At most ~40 MB each, so a file is held in memory and checked before anything reaches the disk.
        let mut gz: Vec<u8> = Vec::with_capacity(f.gz_bytes as usize);
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| format!("Download interrupted: {e}"))?;
            received += chunk.len() as u64;
            gz.extend_from_slice(&chunk);
            if gz.len() as u64 > f.gz_bytes {
                break;
            }
            if received - last > 1_000_000 || received == total {
                last = received;
                on_progress(received, total);
            }
        }
        install(&gz, f, &d)?;
    }
    Ok(d)
}

/// Check, unpack and move into place, so a half-written model is never picked up.
fn install(gz: &[u8], f: &ModelFile, dir: &Path) -> Result<(), String> {
    let hash: String = Sha256::digest(gz).iter().map(|b| format!("{b:02x}")).collect();
    if hash != f.sha256 {
        return Err(format!("{} arrived damaged or incomplete, please retry.", f.name));
    }
    let mut raw = Vec::new();
    flate2::read::GzDecoder::new(gz).read_to_end(&mut raw).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("{}.part", f.name));
    std::fs::write(&tmp, raw).map_err(|e| format!("Couldn't save {}: {e}", f.name))?;
    std::fs::rename(&tmp, dir.join(f.name)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_has_a_listed_file() {
        for (code, _, file) in LANGS {
            assert!(FILES.iter().any(|f| f.name == *file), "{code}: {file}");
        }
    }

    #[test]
    fn codes() {
        assert_eq!(language_code("HI"), Some("hi"));
        assert_eq!(language_code("hi-deva"), Some("hi-Deva"));
        assert_eq!(language_code("zh"), Some("zh-Hans"));
        assert_eq!(language_code("sr-Latn"), Some("sr_latn"));
        assert_eq!(language_code("sw"), None);
        assert_eq!(clean_languages(&["hi", "HI", "en"]).unwrap(), ["hi", "en"]);
        assert!(clean_languages(&["xx"]).is_err());
        assert!(clean_languages::<&str>(&[]).is_err());
    }

    #[test]
    fn damaged_download_is_refused() {
        let d = std::env::temp_dir();
        assert!(install(b"not a model", &FILES[0], &d).is_err());
        assert!(!d.join(FILES[0].name).exists());
    }
}
