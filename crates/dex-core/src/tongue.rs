//! Languages that Dex can hear by itself, with `TinyASR` by Telegram.
//!
//! Each of them is in a file that Dex fetches when somebody picks the language. What is in such a file
//! decides what Dex takes for a request, so it is only used if it is exactly the one that was tested.

/// Where the files are. The revision is part of it, so nobody can put others in their place.
pub const SOURCE: &str = "https://huggingface.co/TelegramMessenger/TinyASR/resolve/a0af25f631486ab93cc7dcc692123e968d31830d/models";

/// A language that Dex can hear without a server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tongue {
    /// How `TinyASR` calls it, such as `en` or `sr-Latn`.
    pub code: &'static str,
    /// Its name in English.
    pub name: &'static str,
    /// Its name in the language itself.
    pub own_name: &'static str,
    /// Somebody who says "Hey Dex" in it was heard, in a test with the voices of the Mac. In others the
    /// name is written down in a way that Dex does not know, or nobody has tried.
    pub knows_name: bool,
    /// The file that it is in. Some languages share one.
    pub pack: &'static Pack,
}

/// A file with one or more languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pack {
    /// Its name, without its ending.
    pub name: &'static str,
    /// How many bytes there are to fetch.
    pub bytes: u64,
    /// The SHA-256 of those, in hexadecimal digits.
    pub sha256: &'static str,
}

impl Tongue {
    /// Returns the language with this code, if Dex can hear it.
    #[must_use]
    pub fn find(code: &str) -> Option<&'static Self> {
        TONGUES.iter().find(|tongue| tongue.code == code)
    }
}

/// All of them: what people use Dex in most, and then by their English name.
pub const TONGUES: &[Tongue] = &[
    tongue("en", "English", "English", true, "en-ru-uk"),
    tongue("hi", "Hindi", "हिन्दी", true, "hi-mr-ur"),
    tongue("es", "Spanish", "Español", false, "en-es-it-pt"),
    tongue("fr", "French", "Français", true, "fr-de"),
    tongue("de", "German", "Deutsch", true, "fr-de"),
    tongue("it", "Italian", "Italiano", true, "en-es-it-pt"),
    tongue("pt", "Portuguese", "Português", false, "en-es-it-pt"),
    tongue("ru", "Russian", "Русский", true, "en-ru-uk"),
    tongue("zh-Hans", "Chinese (simplified)", "简体中文", true, "zh"),
    tongue("zh-Hant", "Chinese (traditional)", "繁體中文", false, "zh"),
    tongue("ja", "Japanese", "日本語", false, "ja"),
    tongue("ko", "Korean", "한국어", true, "ko"),
    tongue("ar", "Arabic", "العربية", true, "ar"),
    tongue("bn", "Bengali", "বাংলা", true, "bn"),
    tongue("ta", "Tamil", "தமிழ்", true, "ta-te-kn-ml"),
    tongue("te", "Telugu", "తెలుగు", true, "ta-te-kn-ml"),
    tongue("mr", "Marathi", "मराठी", false, "hi-mr-ur"),
    tongue("ur", "Urdu", "اردو", false, "hi-mr-ur"),
    tongue("gu", "Gujarati", "ગુજરાતી", false, "gu-bn-pa-si-or-as"),
    tongue("pa", "Punjabi", "ਪੰਜਾਬੀ", false, "gu-bn-pa-si-or-as"),
    tongue("kn", "Kannada", "ಕನ್ನಡ", false, "ta-te-kn-ml"),
    tongue("ml", "Malayalam", "മലയാളം", false, "ta-te-kn-ml"),
    tongue("or", "Odia", "ଓଡ଼ିଆ", false, "gu-bn-pa-si-or-as"),
    tongue("as", "Assamese", "অসমীয়া", false, "gu-bn-pa-si-or-as"),
    tongue("si", "Sinhala", "සිංහල", false, "gu-bn-pa-si-or-as"),
    tongue("af", "Afrikaans", "Afrikaans", false, "nl-sv-no-da-is-af"),
    tongue("sq", "Albanian", "Shqip", false, "ro-sq"),
    tongue("am", "Amharic", "አማርኛ", false, "am"),
    tongue("hy", "Armenian", "Հայերեն", false, "ka-hy"),
    tongue("az", "Azerbaijani", "Azərbaycan", false, "tr-az"),
    tongue("ba", "Bashkir", "Башҡорт", false, "tt-ba"),
    tongue("be", "Belarusian", "Беларуская", false, "be"),
    tongue("bs", "Bosnian", "Bosanski", false, "bg-sr-hr-bs-sl-mk"),
    tongue("bg", "Bulgarian", "Български", false, "bg-sr-hr-bs-sl-mk"),
    tongue("my", "Burmese", "မြန်မာ", false, "my"),
    tongue("yue", "Cantonese", "粵語", false, "yue"),
    tongue("hr", "Croatian", "Hrvatski", false, "bg-sr-hr-bs-sl-mk"),
    tongue("cs", "Czech", "Čeština", false, "pl-cs-sk"),
    tongue("da", "Danish", "Dansk", false, "nl-sv-no-da-is-af"),
    tongue("nl", "Dutch", "Nederlands", false, "nl-sv-no-da-is-af"),
    tongue("et", "Estonian", "Eesti", false, "hu-fi-et"),
    tongue("fi", "Finnish", "Suomi", false, "hu-fi-et"),
    tongue("ka", "Georgian", "ქართული", false, "ka-hy"),
    tongue("el", "Greek", "Ελληνικά", false, "el"),
    tongue("he", "Hebrew", "עברית", false, "he"),
    tongue("hu", "Hungarian", "Magyar", false, "hu-fi-et"),
    tongue("is", "Icelandic", "Íslenska", false, "nl-sv-no-da-is-af"),
    tongue("id", "Indonesian", "Indonesia", true, "id-ms"),
    tongue("kk", "Kazakh", "Қазақ", false, "kk-ky"),
    tongue("km", "Khmer", "ខ្មែរ", false, "en-km"),
    tongue("ku-Kurmanji", "Kurdish (Kurmanji)", "Kurmancî", false, "ku"),
    tongue("ku-Sorani", "Kurdish (Sorani)", "سۆرانی", false, "ku"),
    tongue("ky", "Kyrgyz", "Кыргызча", false, "kk-ky"),
    tongue("lo", "Lao", "ລາວ", false, "th-lo"),
    tongue("lv", "Latvian", "Latviešu", false, "lt-lv"),
    tongue("lt", "Lithuanian", "Lietuvių", false, "lt-lv"),
    tongue("mk", "Macedonian", "Македонски", false, "bg-sr-hr-bs-sl-mk"),
    tongue("ms", "Malay", "Melayu", true, "id-ms"),
    tongue("mn", "Mongolian", "Монгол", false, "mn"),
    tongue("no-Bokmål", "Norwegian (Bokmål)", "Bokmål", false, "nl-sv-no-da-is-af"),
    tongue("no-Nynorsk", "Norwegian (Nynorsk)", "Nynorsk", false, "nl-sv-no-da-is-af"),
    tongue("fa", "Persian", "فارسی", false, "fa"),
    tongue("pl", "Polish", "Polski", false, "pl-cs-sk"),
    tongue("ro", "Romanian", "Română", false, "ro-sq"),
    tongue("sr", "Serbian", "Српски", false, "bg-sr-hr-bs-sl-mk"),
    tongue("sr-Latn", "Serbian (Latin)", "Srpski", false, "bg-sr-hr-bs-sl-mk"),
    tongue("sk", "Slovak", "Slovenčina", false, "pl-cs-sk"),
    tongue("sl", "Slovenian", "Slovenščina", false, "bg-sr-hr-bs-sl-mk"),
    tongue("sv", "Swedish", "Svenska", false, "nl-sv-no-da-is-af"),
    tongue("tg", "Tajik", "Тоҷикӣ", false, "tg"),
    tongue("tt", "Tatar", "Татар", false, "tt-ba"),
    tongue("th", "Thai", "ไทย", false, "th-lo"),
    tongue("tr", "Turkish", "Türkçe", false, "tr-az"),
    tongue("tk", "Turkmen", "Türkmen", false, "tk"),
    tongue("uk", "Ukrainian", "Українська", false, "en-ru-uk"),
    tongue("uz-Latn", "Uzbek (Latin)", "Oʻzbek", false, "uz"),
    tongue("uz-Cyrl", "Uzbek (Cyrillic)", "Ўзбек", false, "uz"),
    tongue("vi", "Vietnamese", "Tiếng Việt", false, "vi"),
];

/// Only runs while Dex is built, so a file that is not there is an error of the compiler.
const fn tongue(
    code: &'static str,
    name: &'static str,
    own_name: &'static str,
    knows_name: bool,
    pack: &'static str,
) -> Tongue {
    let mut at = 0;
    while !is_same(PACKS[at].name.as_bytes(), pack.as_bytes()) {
        at += 1;
    }
    Tongue { code, name, own_name, knows_name, pack: &PACKS[at] }
}

const fn is_same(one: &[u8], other: &[u8]) -> bool {
    let mut at = 0;
    while at < one.len() && at < other.len() && one[at] == other[at] {
        at += 1;
    }
    at == one.len() && at == other.len()
}

/// The files, as they were on 1 January 2027.
const PACKS: &[Pack] = &[
    Pack {
        name: "en-ru-uk",
        bytes: 33_400_935,
        sha256: "5215d4e6c90b9c119f1267862d83833ba5b6ea9c28c5df4ebefe4265e26f2f53",
    },
    Pack {
        name: "hi-mr-ur",
        bytes: 31_845_582,
        sha256: "e3e961db0dfb0fc7508b70015280a1e7aae97d5a458840ca08b7d475e59a94ed",
    },
    Pack {
        name: "en-es-it-pt",
        bytes: 32_201_841,
        sha256: "7f2dcfcf16abd076769291aff538afa48ae08697c1ec69b90c7b9896f28b2e20",
    },
    Pack {
        name: "fr-de",
        bytes: 32_274_593,
        sha256: "bad824503ae2250abab9004e36e863746e540209e01200a2294314e185a6b226",
    },
    Pack {
        name: "zh",
        bytes: 37_248_428,
        sha256: "533cd1ccf30fc6f4e0308dfa81f80f0323bacc51a927c1850a24e7a8e176bb59",
    },
    Pack {
        name: "ja",
        bytes: 38_764_152,
        sha256: "a45ae9ceefd835f445129186d305162ee40a2c7603b2c8bd762e4a51cbb303d7",
    },
    Pack {
        name: "ko",
        bytes: 37_771_646,
        sha256: "90628502ceb88b0d06f7d47a0d01f2a2c5be7ff5df940050c8a58837396a24f0",
    },
    Pack {
        name: "ar",
        bytes: 31_288_180,
        sha256: "ab77dcb6a17fd2b4b0d0ecf1534f6b1147ab28dbabcd6e5a4c4340bdd5eeb4e3",
    },
    Pack {
        name: "bn",
        bytes: 35_834_382,
        sha256: "acf676cdf33b97072f83224a5af7af105f1a4d86d7e448b6a4afc5d387cba791",
    },
    Pack {
        name: "ta-te-kn-ml",
        bytes: 38_749_394,
        sha256: "650a602c38c3472f0edc7aed79419fa059dc1b8887dc2e49e2333503add04853",
    },
    Pack {
        name: "gu-bn-pa-si-or-as",
        bytes: 38_290_793,
        sha256: "5199fb8981ed019731d7baa1b078043607814b9c10ee76f0ef741a4583d9c83d",
    },
    Pack {
        name: "nl-sv-no-da-is-af",
        bytes: 38_278_216,
        sha256: "f3953e13b986071c11fc333ae6d9ca973fc0a67e9364fb5203e4ac7082e8d234",
    },
    Pack {
        name: "ro-sq",
        bytes: 36_809_390,
        sha256: "3ded1e7a2330cf38ebabbf1521d90f91ab6f3c32fbf01be009910fc190546d91",
    },
    Pack {
        name: "am",
        bytes: 36_730_123,
        sha256: "51a75b6df8bdc1b1d220015c5a9849499dfe63b8e1c59b7e9d4fa5777f6bb827",
    },
    Pack {
        name: "ka-hy",
        bytes: 36_813_389,
        sha256: "28977ea8f4dae34968e1bc8f717dc8c34773fdbad97e5991c4fa369e22e5d73b",
    },
    Pack {
        name: "tr-az",
        bytes: 31_313_496,
        sha256: "8c24de3262e4615cb0734a32be7ebf9e48eaddf60d9a9bfd4f95d16bb0691a78",
    },
    Pack {
        name: "tt-ba",
        bytes: 37_754_681,
        sha256: "3417ec872ce7cd9fff0935534a01d788d05b66d5c3e1b6c84f2b46d020442052",
    },
    Pack {
        name: "be",
        bytes: 36_771_925,
        sha256: "550c75a2e67f7d9a8f9a294a30d174ea3d4e6823035ce7905581f034c406f744",
    },
    Pack {
        name: "bg-sr-hr-bs-sl-mk",
        bytes: 36_792_910,
        sha256: "5a0818f88129b4ca15a6e5684901329a056661d9b8b8025d69ac8bb242d9d189",
    },
    Pack {
        name: "my",
        bytes: 35_838_550,
        sha256: "d0deec7b8c745e5f66424c3b98e745d300b0c5f881372a040216dfcbdffda7ce",
    },
    Pack {
        name: "yue",
        bytes: 39_728_127,
        sha256: "8e7cce5aed5c546930259bb7f0eb5073b72194c2a403775b5b30e00c32fec29e",
    },
    Pack {
        name: "pl-cs-sk",
        bytes: 31_813_763,
        sha256: "66ecf9a7b787e9dc77e8b1eb56357e38f309101ea8c531825b34961f8da891fd",
    },
    Pack {
        name: "hu-fi-et",
        bytes: 37_774_766,
        sha256: "1a9748a89206e1dd0d34111d36e9c26e6ce81118da9258287601adcaaebca353",
    },
    Pack {
        name: "el",
        bytes: 35_845_004,
        sha256: "d3f8672c1908d2bcc34c92ee33b32ea89deea0c0e94559b923d5b4a7f3cc2361",
    },
    Pack {
        name: "he",
        bytes: 37_799_563,
        sha256: "dcda824d137c690816796803af6dfccaab82beb3a1d9387e446803b12aa2d365",
    },
    Pack {
        name: "id-ms",
        bytes: 31_307_736,
        sha256: "5f4dc3a9a59b4ffbac3dfcef3cbd487c1859cb3967f38c1400e7a85230ae7eac",
    },
    Pack {
        name: "kk-ky",
        bytes: 37_766_858,
        sha256: "9af0bc3bb49824d7c5e02a9f81118b19d5d8984af75479a8ab18e8e0ccc7bd12",
    },
    Pack {
        name: "en-km",
        bytes: 30_127_841,
        sha256: "3c967ecf85208ef859f8610084df306b844f01a82f072aeda1413f960774d590",
    },
    Pack {
        name: "ku",
        bytes: 36_787_158,
        sha256: "142e1985f19571e75761fecd7d40d27d67f6c21090e4245cdebbb28205b08ae8",
    },
    Pack {
        name: "th-lo",
        bytes: 36_804_870,
        sha256: "0293cfe94a3a344c308365e348570427d6436f7bcc737da961d69eedc4c2b7d8",
    },
    Pack {
        name: "lt-lv",
        bytes: 36_807_639,
        sha256: "908d833e27a77289c20ff114b9567e45836d33eb7b79af037df649906b7d6991",
    },
    Pack {
        name: "mn",
        bytes: 36_715_471,
        sha256: "4ad0c074a4996f2e7de27a96504b5967fb53dc218b1c701c7c7b34d87f50f295",
    },
    Pack {
        name: "fa",
        bytes: 35_815_690,
        sha256: "88dce8f9af55e337f325834222808017fe5764a35e5a8ac52375b4779808e71f",
    },
    Pack {
        name: "tg",
        bytes: 36_742_394,
        sha256: "362f72d70df36b7c7dfeb78b440165d2c3035468dcb39eed0997aa371ebe2f69",
    },
    Pack {
        name: "tk",
        bytes: 36_778_359,
        sha256: "17c8a03f92f6a80f3d20536fea81b685b8fe801f7b2226c767cf0f27fb27c967",
    },
    Pack {
        name: "uz",
        bytes: 34_192_838,
        sha256: "28593eb4d94907077162a508c3953913e25ee1ae7e1c49888812e86e4a955546",
    },
    Pack {
        name: "vi",
        bytes: 36_794_068,
        sha256: "57435cb0ccc03aabd571b15fe550dcb5474f7abc75d4e7f541aaa7d5cf6d25fe",
    },
];

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn every_language_has_a_file_of_its_own_or_shares_one() {
        for tongue in TONGUES {
            let pack = tongue.pack;
            assert!((20_000_000..45_000_000).contains(&pack.bytes), "{}", tongue.code);
            assert!(pack.sha256.len() == 64 && pack.sha256.bytes().all(|b| b.is_ascii_hexdigit()));
            assert_eq!(Tongue::find(tongue.code), Some(tongue));
        }
        let codes: HashSet<_> = TONGUES.iter().map(|tongue| tongue.code).collect();
        assert_eq!(codes.len(), TONGUES.len(), "none is there twice");
        let used: HashSet<_> = TONGUES.iter().map(|tongue| tongue.pack.name).collect();
        assert_eq!(used.len(), PACKS.len(), "no file is left over");
        assert_eq!(Tongue::find("EN"), None);
        assert_eq!(Tongue::find("hi").unwrap().pack.name, "hi-mr-ur");
    }

    #[test]
    fn nobody_can_change_what_is_fetched() {
        let (_, rest) = SOURCE.split_once("/resolve/").unwrap();
        let revision = rest.strip_suffix("/models").unwrap();
        assert!(revision.len() == 40 && revision.bytes().all(|b| b.is_ascii_hexdigit()));
        assert!(SOURCE.starts_with("https://huggingface.co/TelegramMessenger/"));
        // They end up in the path of a file.
        let is_plain = |name: &str| name.bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
        assert!(PACKS.iter().all(|pack| is_plain(pack.name)));
    }
}
