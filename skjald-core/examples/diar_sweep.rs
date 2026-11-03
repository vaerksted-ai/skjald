//! Tries clustering thresholds on one recording and prints how many speakers each gives, with their
//! speech time and the pairwise similarity of the cluster voice prints.
//!   cargo run --release -p skjald-core --example diar_sweep --features diarization -- <audio> <models/diarization dir> [thresholds...]
use sherpa_onnx::{
    FastClusteringConfig, OfflineSpeakerDiarization, OfflineSpeakerDiarizationConfig, OfflineSpeakerSegmentationModelConfig,
    OfflineSpeakerSegmentationPyannoteModelConfig, SpeakerEmbeddingExtractor, SpeakerEmbeddingExtractorConfig,
};
use skjald_core::engines::voiceprint;
use std::collections::HashMap;

fn main() {
    let mut args = std::env::args().skip(1);
    let audio = std::path::PathBuf::from(args.next().expect("audio"));
    let dir = std::path::PathBuf::from(args.next().expect("models/diarization dir"));
    let thresholds: Vec<f32> = args.map(|a| a.parse().unwrap()).collect();
    let samples = skjald_core::engines::audio16k::decode_16k_mono(&audio).expect("decode");
    let seg = dir.join("sherpa-onnx-pyannote-segmentation-3-0/model.onnx");
    let emb = dir.join("nemo_en_titanet_small.onnx");
    for th in thresholds {
        let config = OfflineSpeakerDiarizationConfig {
            segmentation: OfflineSpeakerSegmentationModelConfig {
                pyannote: OfflineSpeakerSegmentationPyannoteModelConfig { model: Some(seg.to_string_lossy().into_owned()) },
                ..Default::default()
            },
            embedding: SpeakerEmbeddingExtractorConfig { model: Some(emb.to_string_lossy().into_owned()), ..Default::default() },
            clustering: FastClusteringConfig { num_clusters: -1, threshold: th },
            ..Default::default()
        };
        let sd = OfflineSpeakerDiarization::create(&config).expect("create");
        let result = sd.process(&samples).expect("process");
        let segs: Vec<(f32, f32, i32)> = result.sort_by_start_time().into_iter().map(|s| (s.start, s.end, s.speaker)).collect();
        let mut dur: HashMap<i32, f32> = HashMap::new();
        let mut ranges: HashMap<i32, Vec<(usize, usize)>> = HashMap::new();
        for (s, e, c) in &segs {
            *dur.entry(*c).or_default() += e - s;
            ranges.entry(*c).or_default().push(((*s * 16000.0) as usize, ((*e * 16000.0) as usize).min(samples.len())));
        }
        let ex = SpeakerEmbeddingExtractor::create(&SpeakerEmbeddingExtractorConfig { model: Some(emb.to_string_lossy().into_owned()), ..Default::default() }).unwrap();
        let mut embs: Vec<(i32, Vec<f32>)> = Vec::new();
        let mut ids: Vec<i32> = dur.keys().copied().collect();
        ids.sort_by(|a, b| dur[b].total_cmp(&dur[a]));
        for c in &ids {
            let mut cat = Vec::new();
            for (s, e) in &ranges[c] {
                if e > s {
                    cat.extend_from_slice(&samples[*s..*e]);
                }
            }
            if let Some(v) = voiceprint::compute_embedding_chunked(&ex, 16000, &cat) {
                embs.push((*c, v));
            }
        }
        println!("== threshold {th}: {} clusters", ids.len());
        for c in &ids {
            println!("   cluster {c}: {:.0}s", dur[c]);
        }
        for (i, (a, ea)) in embs.iter().enumerate() {
            for (b, eb) in embs.iter().skip(i + 1) {
                println!("   sim {a}-{b}: {:.2}", voiceprint::cosine_similarity(ea, eb));
            }
        }
    }
}
