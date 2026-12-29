//! Dictation without a microphone: plays a media file into it at real speed (or `--fast`).
//! cargo run -p lt-core --example dictate -- talk.wav [--fast]
use std::sync::{atomic::AtomicBool, mpsc::channel};
use std::time::{Duration, Instant};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let fast = a.iter().any(|x| x == "--fast");
    let pcm = lt_core::engine::decode_audio(a[0].as_ref(), &AtomicBool::new(false)).unwrap();
    let (tx, rx) = channel();
    let t0 = Instant::now();
    std::thread::spawn(move || {
        for (i, c) in pcm.chunks(1600).enumerate() {
            if !fast {
                std::thread::sleep((t0 + Duration::from_millis(100 * (i as u64 + 1))).saturating_duration_since(Instant::now()));
            }
            let _ = tx.send(c.to_vec());
        }
        eprintln!("[{:.1}s] -- audio over", t0.elapsed().as_secs_f32());
    });
    let mut first = true;
    lt_core::Transcriber::new(lt_core::default_models_dir())
        .dictate(rx, &mut |d| {
            let partial = matches!(d, lt_core::Dictated::Partial(_));
            if !partial || first {
                let (k, t) = match &d { lt_core::Dictated::Language(t) => ("LANG", t), lt_core::Dictated::Partial(t) => ("  ..", t), lt_core::Dictated::Final(t) => ("TEXT", t) };
                println!("[{:.1}s] {k} {t}", t0.elapsed().as_secs_f32());
            }
            first = !partial;
        })
        .unwrap();
    println!("[{:.1}s] done", t0.elapsed().as_secs_f32());
}
