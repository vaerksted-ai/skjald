//! Where model files are fetched from.
//!
//! By default the app downloads each model from the place its authors publish it (Hugging Face, the
//! sherpa-onnx releases on GitHub, and the host the Parakeet v3 files have always come from). A
//! release can point all of them at storage we run instead, so a design partner's first launch does
//! not depend on someone else's server staying up: build with `SKJALD_MODELS_URL=https://models.example.com`.
//!
//! The mirror keeps each file at the same path as upstream, under its host:
//! `https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin` is fetched from
//! `https://models.example.com/huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin`. That
//! needs no per-model table and no change to the existing size checks. `scripts/mirror-models.sh` fills
//! such a mirror from [`all_model_urls`], so it cannot drift from what the app downloads.
//!
//! Only `https://` addresses are rewritten (tests and local servers use `http://`).

/// Set at build time, like `SKJALD_CLOUD_URL`. Empty or unset: download from upstream.
pub const MIRROR_BASE: Option<&str> = option_env!("SKJALD_MODELS_URL");

/// The address to fetch `url` from in this build.
pub fn rewrite(url: &str) -> String {
    rewrite_with(MIRROR_BASE, url)
}

pub fn rewrite_with(base: Option<&str>, url: &str) -> String {
    let Some(base) = base.map(str::trim).filter(|b| !b.is_empty()) else {
        return url.to_string();
    };
    let Some(rest) = url.strip_prefix("https://") else {
        return url.to_string();
    };
    format!("{}/{}", base.trim_end_matches('/'), rest)
}

/// Every model address the app can download from, in upstream form, sorted and without repeats.
pub fn all_model_urls() -> Vec<String> {
    let mut urls = crate::onboarding::speech::catalogue_urls();
    urls.extend(crate::llm::builtin_models::get_available_models().into_iter().map(|m| m.download_url));
    urls.extend(crate::engines::diarization::model_urls());
    urls.sort();
    urls.dedup();
    urls
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_mirror_the_address_is_unchanged() {
        let u = "https://huggingface.co/a/b/resolve/main/x.bin";
        assert_eq!(rewrite_with(None, u), u);
        assert_eq!(rewrite_with(Some(""), u), u);
        assert_eq!(rewrite_with(Some("  "), u), u);
    }

    #[test]
    fn a_mirror_keeps_the_upstream_host_and_path() {
        assert_eq!(
            rewrite_with(Some("https://models.example.com"), "https://huggingface.co/a/b/resolve/main/x.bin"),
            "https://models.example.com/huggingface.co/a/b/resolve/main/x.bin"
        );
        // A trailing slash on the base makes no difference.
        assert_eq!(
            rewrite_with(Some("https://models.example.com/"), "https://github.com/k2-fsa/r/releases/download/t/f.onnx"),
            "https://models.example.com/github.com/k2-fsa/r/releases/download/t/f.onnx"
        );
    }

    #[test]
    fn local_and_plain_http_addresses_are_never_rewritten() {
        assert_eq!(rewrite_with(Some("https://m.example.com"), "http://127.0.0.1:9999/x.bin"), "http://127.0.0.1:9999/x.bin");
    }

    #[test]
    fn every_model_address_is_https_and_names_a_file() {
        let urls = all_model_urls();
        assert!(urls.len() >= 12, "the catalogues are not empty: {}", urls.len());
        for u in &urls {
            assert!(u.starts_with("https://"), "{u} must be https so a mirror can serve it");
            assert!(!u.ends_with('/'), "{u} must name a file");
        }
        // The default speech model, a write-up model, a Whisper model and the speaker models are all in.
        let has = |needle: &str| urls.iter().any(|u| u.contains(needle));
        assert!(has("parakeet-tdt-0.6b-v3"), "the default Parakeet model");
        assert!(has("Qwen3.5-2B-GGUF"), "a write-up model");
        assert!(has("ggml-base.bin"), "a Whisper model");
        assert!(has("sherpa-onnx-pyannote-segmentation"), "the speaker segmentation model");
        assert!(has("nemo_en_titanet_small.onnx"), "the speaker embedding model");
    }

    #[test]
    fn every_address_is_still_unique_after_mirroring() {
        let mirrored: std::collections::BTreeSet<String> =
            all_model_urls().iter().map(|u| rewrite_with(Some("https://m.example.com"), u)).collect();
        assert_eq!(mirrored.len(), all_model_urls().len());
    }
}
