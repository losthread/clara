use anyhow::{anyhow, bail, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};
use std::env;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const SAMPLE_RATE: u32 = 16_000;
const CHUNK: usize = 1_280; // 80 ms at 16 kHz
const WAKE_MODEL_DIR: &str = "vosk-model-small-en-us-0.15";
const WAKE_MODEL_URL: &str = "https://alphacephei.com/vosk/models/vosk-model-small-en-us-0.15.zip";
const MODEL_FILE: &str = "parakeet-unified-en-0.6b-Q8_0.gguf";
const MODEL_URL: &str = "https://huggingface.co/handy-computer/parakeet-unified-en-0.6b-gguf/resolve/main/parakeet-unified-en-0.6b-Q8_0.gguf";

#[cfg(target_os = "macos")]
const PASTE_SCRIPT: &str = r#"
on run argv
  set targetTTY to item 1 of argv
  tell application "Terminal"
    activate
    repeat with w in windows
      if (tty of selected tab of w) is targetTTY then
        set frontmost of w to true
        exit repeat
      end if
    end repeat
  end tell
  delay 0.15
  tell application "System Events"
    keystroke "v" using command down
    delay 0.1
    key code 36
  end tell
end run
"#;

fn main() -> Result<()> {
    let home = home_dir()?;
    let cache = home.join(".cache/clara");
    fs::create_dir_all(&cache)?;

    let wake_dir = ensure_wake_model(&cache)?;
    let model = utter::Model::open(&wake_dir)
        .with_context(|| format!("failed to open wake-word model {}", wake_dir.display()))?;
    let grammar = vec!["clara".to_string(), "[unk]".to_string()];
    let mut rec = utter::Recognizer::new(&model, SAMPLE_RATE as f32, &grammar)
        .context("failed to create wake-word recognizer")?;

    let transcribe_bin = find_transcribe_bin(&home)?;
    let model_path = ensure_model(&cache, &home)?;
    let sounds = sounds_dir(&home);

    println!("Listening for: Clara (model: {})", wake_dir.display());
    println!("Transcriber:   {}", transcribe_bin.display());

    let (_stream, rx, in_rate) = start_capture()?;
    let mut resampler = Resampler::new(in_rate);
    let mut pcm: Vec<i16> = Vec::new();
    let mut chunks: Vec<i16> = Vec::new();

    let mut recording = false;
    let mut speech_seen = false;
    let mut rec_start = Instant::now();
    let mut last_voice = Instant::now();
    let mut last_trigger: Option<Instant> = None;
    let mut noise_floor = 150.0f64;

    loop {
        let mono = rx.recv()?;
        pcm.extend_from_slice(&resampler.process(&mono));

        while pcm.len() >= CHUNK {
            let block: Vec<i16> = pcm.drain(..CHUNK).collect();
            let now = Instant::now();
            let level = rms(&block);

            if !recording {
                noise_floor = 0.95 * noise_floor + 0.05 * level;
                let step = rec.accept(&block);
                if step.endpoint {
                    let result = rec.result().to_string();
                    let text = json_text(&result);
                    let cooled = last_trigger
                        .map_or(true, |t| now.duration_since(t) >= Duration::from_secs(2));
                    if has_wake_word(&text) && cooled {
                        println!("[{}] Detected 'clara' -> start recording", timestamp());
                        play_sound(&sounds, "marimba_start.wav");
                        last_trigger = Some(now);
                        recording = true;
                        speech_seen = false;
                        rec_start = now;
                        chunks.clear();
                        rec.reset();
                    }
                }
                continue;
            }

            chunks.extend_from_slice(&block);
            if level > 300.0f64.max(noise_floor * 3.0) {
                speech_seen = true;
                last_voice = now;
            }

            let stop = (speech_seen
                && now.duration_since(last_voice) >= Duration::from_millis(1500))
                || (!speech_seen && now.duration_since(rec_start) >= Duration::from_secs(6))
                || now.duration_since(rec_start) >= Duration::from_secs(60);
            if stop {
                println!("[{}] Silence -> transcribe", timestamp());
                play_sound(&sounds, "marimba_stop.wav");
                recording = false;
                last_trigger = Some(now);
                let samples = std::mem::take(&mut chunks);
                rec.reset();
                if speech_seen {
                    match transcribe(&transcribe_bin, &model_path, &samples) {
                        Ok(text) if !text.is_empty() => {
                            println!("Transcript: {text}");
                            if let Err(e) = paste_into_hermes(&text) {
                                eprintln!("Paste failed: {e:#}");
                            }
                        }
                        Ok(_) => {}
                        Err(e) => eprintln!("Transcription failed: {e:#}"),
                    }
                }
            }
        }
    }
}

fn home_dir() -> Result<PathBuf> {
    env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("HOME is not set"))
}

fn download(url: &str, dest: &Path) -> Result<()> {
    let status = Command::new("curl")
        .args(["-fL", "--retry", "3", "-o"])
        .arg(dest)
        .arg(url)
        .status()
        .context("failed to run curl")?;
    if !status.success() {
        let _ = fs::remove_file(dest);
        bail!("download failed: {url}");
    }
    Ok(())
}

fn ensure_wake_model(cache: &Path) -> Result<PathBuf> {
    let dir = cache.join(WAKE_MODEL_DIR);
    if dir.is_dir() {
        return Ok(dir);
    }
    println!("Downloading local wake-word model (~40 MB)...");
    let zip = cache.join(format!("{WAKE_MODEL_DIR}.zip"));
    download(WAKE_MODEL_URL, &zip)?;
    let status = if cfg!(target_os = "windows") {
        Command::new("tar")
            .arg("-xf")
            .arg(&zip)
            .arg("-C")
            .arg(cache)
            .status()
    } else {
        Command::new("unzip")
            .args(["-q", "-o"])
            .arg(&zip)
            .arg("-d")
            .arg(cache)
            .status()
    };
    let _ = fs::remove_file(&zip);
    let status = status.context("failed to run unzip")?;
    if !status.success() {
        bail!("failed to unzip wake-word model");
    }
    Ok(dir)
}

fn ensure_model(cache: &Path, home: &Path) -> Result<PathBuf> {
    let local = cache.join(MODEL_FILE);
    if local.is_file() {
        return Ok(local);
    }
    let snapshots = home.join(
        ".cache/huggingface/hub/models--handy-computer--parakeet-unified-en-0.6b-gguf/snapshots",
    );
    if let Ok(entries) = fs::read_dir(snapshots) {
        for entry in entries.flatten() {
            let path = entry.path().join(MODEL_FILE);
            if path.is_file() {
                return Ok(path);
            }
        }
    }
    println!("Downloading Parakeet English 0.6B model (~700 MB)...");
    download(MODEL_URL, &local)?;
    Ok(local)
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let paths = env::var_os("PATH")?;
    for dir in env::split_paths(&paths) {
        let path = dir.join(name);
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

fn find_transcribe_bin(home: &Path) -> Result<PathBuf> {
    if let Some(path) = env::var_os("CLARA_TRANSCRIBE_BIN").map(PathBuf::from) {
        if path.is_file() {
            return Ok(path);
        }
    }
    let name = format!("transcribe-cli{}", env::consts::EXE_SUFFIX);
    let rels = [Path::new("bin").join(&name), PathBuf::from(&name)];
    if let Ok(exe) = env::current_exe() {
        for ancestor in exe.ancestors().skip(1).take(5) {
            for rel in &rels {
                let path = ancestor.join(rel);
                if path.is_file() {
                    return Ok(path);
                }
            }
        }
    }
    if let Ok(cwd) = env::current_dir() {
        for rel in &rels {
            let path = cwd.join(rel);
            if path.is_file() {
                return Ok(path);
            }
        }
    }
    if let Some(path) = find_in_path(&name) {
        return Ok(path);
    }
    let candidates = [
        home.join("Desktop/bots/transcribe.cpp/build/bin").join(&name),
        home.join("Desktop/bots/transcribe.cpp/build/bin/Release").join(&name),
        home.join(".local/bin").join(&name),
        PathBuf::from("/opt/homebrew/bin").join(&name),
        PathBuf::from("/usr/local/bin").join(&name),
    ];
    for path in candidates {
        if path.is_file() {
            return Ok(path);
        }
    }
    bail!("transcribe-cli not found; build transcribe.cpp or put transcribe-cli on PATH")
}

fn sounds_dir(home: &Path) -> PathBuf {
    if let Some(dir) = env::var_os("CLARA_SOUNDS_DIR") {
        return PathBuf::from(dir);
    }
    if let Ok(exe) = env::current_exe() {
        for ancestor in exe.ancestors().skip(1).take(5) {
            let dir = ancestor.join("sounds");
            if dir.is_dir() {
                return dir;
            }
        }
    }
    if let Ok(cwd) = env::current_dir() {
        let dir = cwd.join("sounds");
        if dir.is_dir() {
            return dir;
        }
    }
    home.join("Desktop/bots/clara/sounds")
}

fn play_sound(dir: &Path, name: &str) {
    let path = dir.join(name);
    if !path.is_file() {
        return;
    }
    if let Some(mut child) = spawn_audio(&path) {
        thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

#[cfg(target_os = "macos")]
fn spawn_audio(path: &Path) -> Option<Child> {
    Command::new("afplay")
        .arg(path)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

#[cfg(target_os = "linux")]
fn spawn_audio(path: &Path) -> Option<Child> {
    for program in ["paplay", "pw-play", "aplay"] {
        let mut cmd = Command::new(program);
        if program == "aplay" {
            cmd.arg("-q");
        }
        if let Ok(child) = cmd
            .arg(path)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            return Some(child);
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn spawn_audio(path: &Path) -> Option<Child> {
    let escaped = path.to_string_lossy().replace('\'', "''");
    let script = format!("(New-Object Media.SoundPlayer '{escaped}').PlaySync()");
    Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn spawn_audio(_path: &Path) -> Option<Child> {
    None
}

fn timestamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!(
        "{:02}:{:02}:{:02}Z",
        (secs / 3600) % 24,
        (secs / 60) % 60,
        secs % 60
    )
}

fn rms(samples: &[i16]) -> f64 {
    let sum: f64 = samples.iter().map(|&v| (v as f64) * (v as f64)).sum();
    (sum / samples.len() as f64).sqrt()
}

fn json_text(json: &str) -> String {
    serde_json::from_str::<serde_json::Value>(json)
        .ok()
        .and_then(|v| v.get("text").and_then(|t| t.as_str()).map(String::from))
        .unwrap_or_default()
}

fn has_wake_word(text: &str) -> bool {
    text.split_whitespace().any(|word| {
        word.trim_matches(|c: char| !c.is_alphanumeric())
            .eq_ignore_ascii_case("clara")
    })
}

struct Resampler {
    step: f64,
    next_out: f64,
    prev: Option<f32>,
    total_in: u64,
}

impl Resampler {
    fn new(in_rate: u32) -> Self {
        Resampler {
            step: in_rate as f64 / SAMPLE_RATE as f64,
            next_out: 0.0,
            prev: None,
            total_in: 0,
        }
    }

    fn process(&mut self, input: &[f32]) -> Vec<i16> {
        if input.is_empty() {
            return Vec::new();
        }
        let base = if self.prev.is_some() {
            self.total_in as f64 - 1.0
        } else {
            self.total_in as f64
        };
        let mut buf = Vec::with_capacity(input.len() + 1);
        if let Some(prev) = self.prev {
            buf.push(prev);
        }
        buf.extend_from_slice(input);
        let end = self.total_in as f64 + input.len() as f64 - 1.0;
        let mut out = Vec::new();
        while self.next_out <= end {
            let rel = self.next_out - base;
            let i = rel.floor() as usize;
            let frac = (rel - i as f64) as f32;
            let a = buf[i];
            let b = buf.get(i + 1).copied().unwrap_or(a);
            let sample = a + (b - a) * frac;
            out.push((sample.clamp(-1.0, 1.0) * i16::MAX as f32) as i16);
            self.next_out += self.step;
        }
        self.prev = input.last().copied();
        self.total_in += input.len() as u64;
        out
    }
}

fn build_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    channels: usize,
    tx: Sender<Vec<f32>>,
) -> Result<cpal::Stream>
where
    T: SizedSample + Sample,
    f32: FromSample<T>,
{
    let err_fn = |err| eprintln!("Audio error: {err}");
    let stream = device.build_input_stream(
        config,
        move |data: &[T], _| {
            let mono: Vec<f32> = data
                .chunks(channels)
                .filter_map(|frame| frame.first().map(|s| f32::from_sample(*s)))
                .collect();
            let _ = tx.send(mono);
        },
        err_fn,
        None,
    )?;
    Ok(stream)
}

fn start_capture() -> Result<(cpal::Stream, Receiver<Vec<f32>>, u32)> {
    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .ok_or_else(|| anyhow!("no microphone found"))?;
    let supported = device.default_input_config()?;
    let sample_rate = supported.sample_rate().0;
    let channels = supported.channels() as usize;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let (tx, rx) = mpsc::channel();
    let stream = match format {
        SampleFormat::F32 => build_stream::<f32>(&device, &config, channels, tx)?,
        SampleFormat::F64 => build_stream::<f64>(&device, &config, channels, tx)?,
        SampleFormat::I8 => build_stream::<i8>(&device, &config, channels, tx)?,
        SampleFormat::I16 => build_stream::<i16>(&device, &config, channels, tx)?,
        SampleFormat::I32 => build_stream::<i32>(&device, &config, channels, tx)?,
        SampleFormat::I64 => build_stream::<i64>(&device, &config, channels, tx)?,
        SampleFormat::U8 => build_stream::<u8>(&device, &config, channels, tx)?,
        SampleFormat::U16 => build_stream::<u16>(&device, &config, channels, tx)?,
        SampleFormat::U32 => build_stream::<u32>(&device, &config, channels, tx)?,
        SampleFormat::U64 => build_stream::<u64>(&device, &config, channels, tx)?,
        other => bail!("unsupported audio sample format: {other:?}"),
    };
    stream.play()?;
    Ok((stream, rx, sample_rate))
}

fn write_wav(path: &Path, samples: &[i16]) -> Result<()> {
    let data_len = samples.len() * 2;
    let mut file = File::create(path)?;
    file.write_all(b"RIFF")?;
    file.write_all(&((36 + data_len) as u32).to_le_bytes())?;
    file.write_all(b"WAVEfmt ")?;
    file.write_all(&16u32.to_le_bytes())?;
    file.write_all(&1u16.to_le_bytes())?;
    file.write_all(&1u16.to_le_bytes())?;
    file.write_all(&SAMPLE_RATE.to_le_bytes())?;
    file.write_all(&(SAMPLE_RATE * 2).to_le_bytes())?;
    file.write_all(&2u16.to_le_bytes())?;
    file.write_all(&16u16.to_le_bytes())?;
    file.write_all(b"data")?;
    file.write_all(&(data_len as u32).to_le_bytes())?;
    for sample in samples {
        file.write_all(&sample.to_le_bytes())?;
    }
    Ok(())
}

fn transcribe(bin: &Path, model: &Path, samples: &[i16]) -> Result<String> {
    let wav = env::temp_dir().join(format!("clara-{}.wav", std::process::id()));
    write_wav(&wav, samples)?;
    let output = Command::new(bin)
        .arg("-q")
        .arg("-m")
        .arg(model)
        .arg(&wav)
        .output();
    let _ = fs::remove_file(&wav);
    let output = output.context("failed to run transcribe-cli")?;
    if !output.status.success() {
        bail!(
            "transcribe-cli failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(stdout
        .lines()
        .find_map(|line| line.strip_prefix("text: "))
        .unwrap_or("")
        .trim()
        .to_string())
}

#[cfg(target_os = "macos")]
fn get_clipboard() -> Vec<u8> {
    Command::new("pbpaste")
        .output()
        .map(|o| o.stdout)
        .unwrap_or_default()
}

#[cfg(target_os = "macos")]
fn set_clipboard(bytes: &[u8]) -> Result<()> {
    let mut child = Command::new("pbcopy")
        .stdin(Stdio::piped())
        .spawn()
        .context("failed to run pbcopy")?;
    {
        let mut stdin = child.stdin.take().ok_or_else(|| anyhow!("pbcopy stdin missing"))?;
        stdin.write_all(bytes)?;
    }
    let status = child.wait()?;
    if !status.success() {
        bail!("pbcopy failed");
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn find_hermes_tty() -> Result<Option<String>> {
    let out = Command::new("ps")
        .args(["-axo", "tty=,command="])
        .output()
        .context("failed to run ps")?;
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let Some(tty) = fields.next() else { continue };
        if tty.starts_with('?') || !line.contains("hermes_cli.main") {
            continue;
        }
        return Ok(Some(tty.to_string()));
    }
    Ok(None)
}

#[cfg(target_os = "macos")]
fn paste_into_hermes(text: &str) -> Result<()> {
    let prev_clip = get_clipboard();
    let prev_app = Command::new("osascript")
        .args([
            "-e",
            "tell application \"System Events\" to get name of first process whose frontmost is true",
        ])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();

    set_clipboard(text.as_bytes())?;
    let mut activated = false;

    let result = (|| -> Result<()> {
        let Some(tty) = find_hermes_tty()? else {
            let _ = Command::new("osascript")
                .args([
                    "-e",
                    "display notification \"Hermes not running\" with title \"Clara\"",
                ])
                .status();
            return Ok(());
        };

        activated = true;
        let mut child = Command::new("osascript")
            .arg("-")
            .arg(format!("/dev/{tty}"))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .context("failed to run osascript")?;
        {
            let mut stdin = child.stdin.take().ok_or_else(|| anyhow!("osascript stdin missing"))?;
            stdin.write_all(PASTE_SCRIPT.as_bytes())?;
        }
        let status = child.wait()?;
        if !status.success() {
            bail!("osascript failed with status {status}");
        }
        thread::sleep(Duration::from_millis(400));
        Ok(())
    })();

    let _ = set_clipboard(&prev_clip);
    if activated && !prev_app.is_empty() {
        let script = format!(
            "tell application \"{}\" to activate",
            prev_app.replace('"', "\\\"")
        );
        let _ = Command::new("osascript")
            .args(["-e", &script])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    result
}

#[cfg(target_os = "linux")]
fn get_clipboard() -> Vec<u8> {
    let wayland = env::var_os("WAYLAND_DISPLAY").is_some();
    let commands: Vec<(&str, Vec<&str>)> = if wayland {
        vec![
            ("wl-paste", vec!["--no-newline"]),
            ("xclip", vec!["-selection", "clipboard", "-o"]),
            ("xsel", vec!["--clipboard", "--output"]),
        ]
    } else {
        vec![
            ("xclip", vec!["-selection", "clipboard", "-o"]),
            ("xsel", vec!["--clipboard", "--output"]),
            ("wl-paste", vec!["--no-newline"]),
        ]
    };
    for (program, args) in commands {
        if let Ok(output) = Command::new(program).args(&args).output() {
            if output.status.success() {
                return output.stdout;
            }
        }
    }
    Vec::new()
}

#[cfg(target_os = "linux")]
fn set_clipboard(bytes: &[u8]) -> Result<()> {
    let wayland = env::var_os("WAYLAND_DISPLAY").is_some();
    let commands: Vec<(&str, Vec<&str>)> = if wayland {
        vec![
            ("wl-copy", vec![]),
            ("xclip", vec!["-selection", "clipboard", "-i"]),
            ("xsel", vec!["--clipboard", "--input"]),
        ]
    } else {
        vec![
            ("xclip", vec!["-selection", "clipboard", "-i"]),
            ("xsel", vec!["--clipboard", "--input"]),
            ("wl-copy", vec![]),
        ]
    };
    for (program, args) in commands {
        let mut child = match Command::new(program)
            .args(&args)
            .stdin(Stdio::piped())
            .spawn()
        {
            Ok(child) => child,
            Err(_) => continue,
        };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(bytes);
        }
        if child.wait().map(|s| s.success()).unwrap_or(false) {
            return Ok(());
        }
    }
    bail!("no clipboard tool found; install wl-clipboard or xclip")
}

#[cfg(target_os = "linux")]
fn paste_into_hermes(text: &str) -> Result<()> {
    let prev_clip = get_clipboard();
    set_clipboard(text.as_bytes())?;
    let result = (|| -> Result<()> {
        let wayland = env::var_os("WAYLAND_DISPLAY").is_some();
        let paste = if wayland {
            Command::new("wtype")
                .args(["-M", "ctrl", "-P", "v", "-p", "v", "-m", "ctrl"])
                .status()
        } else {
            Command::new("xdotool")
                .args(["key", "--clearmodifiers", "ctrl+v"])
                .status()
        };
        let paste = paste.context("failed to send paste keystroke")?;
        if !paste.success() {
            bail!("paste keystroke failed with status {paste}");
        }
        let enter = if wayland {
            Command::new("wtype").args(["-P", "Return", "-p", "Return"]).status()
        } else {
            Command::new("xdotool").args(["key", "Return"]).status()
        };
        let enter = enter.context("failed to send Enter key")?;
        if !enter.success() {
            bail!("Enter key failed with status {enter}");
        }
        thread::sleep(Duration::from_millis(400));
        Ok(())
    })();
    let _ = set_clipboard(&prev_clip);
    result
}

#[cfg(target_os = "windows")]
fn get_clipboard() -> Vec<u8> {
    Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-Clipboard -Raw",
        ])
        .output()
        .map(|o| o.stdout)
        .unwrap_or_default()
}

#[cfg(target_os = "windows")]
fn set_clipboard(bytes: &[u8]) -> Result<()> {
    let mut child = Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "$in=[Console]::In.ReadToEnd(); Set-Clipboard -Value $in",
        ])
        .stdin(Stdio::piped())
        .spawn()
        .context("failed to run powershell")?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(bytes)?;
    }
    let status = child.wait()?;
    if !status.success() {
        bail!("Set-Clipboard failed");
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn paste_into_hermes(text: &str) -> Result<()> {
    let prev_clip = get_clipboard();
    set_clipboard(text.as_bytes())?;
    let result = (|| -> Result<()> {
        let script = r#"$ws = New-Object -ComObject WScript.Shell
[void]$ws.AppActivate('Hermes')
Start-Sleep -Milliseconds 150
$ws.SendKeys('^v')
Start-Sleep -Milliseconds 100
$ws.SendKeys('{ENTER}')"#;
        let status = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .status()
            .context("failed to run powershell")?;
        if !status.success() {
            bail!("powershell paste failed with status {status}");
        }
        thread::sleep(Duration::from_millis(400));
        Ok(())
    })();
    let _ = set_clipboard(&prev_clip);
    result
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn get_clipboard() -> Vec<u8> {
    Vec::new()
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn set_clipboard(_bytes: &[u8]) -> Result<()> {
    bail!("clipboard unsupported on this platform")
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn paste_into_hermes(_text: &str) -> Result<()> {
    bail!("pasting unsupported on this platform")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resamples_48k_to_16k() {
        let mut resampler = Resampler::new(48_000);
        let input = vec![1.0f32; 48];
        let output = resampler.process(&input);
        assert_eq!(output.len(), 16);
        assert!(output.iter().all(|&s| s == i16::MAX));
    }

    #[test]
    fn parses_wake_result() {
        let json = r#"{"text": "clara"}"#;
        let text = json_text(json);
        assert_eq!(text, "clara");
        assert!(has_wake_word(&text));
        assert!(!has_wake_word("hello"));
    }
}
