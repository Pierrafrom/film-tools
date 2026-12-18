//! Media facts from ffprobe, found in parallel and cached (spec 004 R5, D1).

use std::collections::HashMap;
use std::fs;
use std::io;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

const MAX_WORKERS: usize = 8;
/// A video on a stalled drive must not hang the dashboard (same limit as
/// fetch-subs).
const PROBE_TIMEOUT: Duration = Duration::from_mins(1);
const PROBE_POLL: Duration = Duration::from_millis(20);
const CACHE_VERSION: u32 = 1;

/// What filmdash shows about a video.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaInfo {
    /// Duration in whole seconds.
    pub duration_seconds: Option<u64>,
    /// Width of the first video stream.
    pub width: Option<u32>,
    /// Height of the first video stream.
    pub height: Option<u32>,
    /// Codec of the first video stream (`h264`, `hevc`).
    pub video_codec: Option<String>,
    /// Language tags of the audio streams, in order.
    pub audio_languages: Vec<String>,
    /// Language tags of the subtitle streams, in order.
    pub subtitle_languages: Vec<String>,
}

impl MediaInfo {
    /// The duration, if known.
    pub fn duration(&self) -> Option<Duration> {
        self.duration_seconds.map(Duration::from_secs)
    }

    /// A resolution label from the width (`1912x800` is 1080p).
    pub fn resolution(&self) -> Option<String> {
        let width = self.width?;
        Some(match width {
            3_800.. => "2160p".to_owned(),
            1_900.. => "1080p".to_owned(),
            1_260.. => "720p".to_owned(),
            _ => format!("{}p", self.height?),
        })
    }
}

#[derive(Deserialize)]
struct ProbeOutput {
    #[serde(default)]
    streams: Vec<ProbeStream>,
    format: Option<ProbeFormat>,
}

#[derive(Deserialize)]
struct ProbeStream {
    codec_type: Option<String>,
    codec_name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    #[serde(default)]
    tags: HashMap<String, String>,
}

#[derive(Deserialize)]
struct ProbeFormat {
    duration: Option<String>,
}

/// Parse the JSON `ffprobe -show_entries … -of json` prints.
///
/// # Errors
///
/// The JSON error for output that is not ffprobe JSON.
pub fn parse_ffprobe(json: &str) -> serde_json::Result<MediaInfo> {
    let output: ProbeOutput = serde_json::from_str(json)?;
    let language = |stream: &ProbeStream| stream.tags.get("language").cloned().unwrap_or_default();
    let of_type = |kind: &'static str| {
        output
            .streams
            .iter()
            .filter(move |stream| stream.codec_type.as_deref() == Some(kind))
    };
    let video = of_type("video").next();
    let duration_seconds = output
        .format
        .as_ref()
        .and_then(|format| format.duration.as_deref()?.split('.').next()?.parse().ok());
    Ok(MediaInfo {
        duration_seconds,
        width: video.and_then(|stream| stream.width),
        height: video.and_then(|stream| stream.height),
        video_codec: video.and_then(|stream| stream.codec_name.clone()),
        audio_languages: of_type("audio").map(language).collect(),
        subtitle_languages: of_type("subtitle").map(language).collect(),
    })
}

/// Reads the media facts of one video.
pub trait Prober: Sync {
    /// Probe `video`; `None` when it cannot be read.
    fn probe(&self, video: &Path) -> Option<MediaInfo>;
}

/// The real prober: runs `ffprobe` from `PATH`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Ffprobe;

impl Ffprobe {
    /// Tell whether `ffprobe` can be started.
    pub fn is_available() -> bool {
        Command::new("ffprobe")
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }
}

/// Wait for `child` up to `timeout`, killing it past that; `None` on
/// timeout or a wait error.
fn wait_within(child: &mut Child, timeout: Duration) -> Option<ExitStatus> {
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if started.elapsed() < timeout => thread::sleep(PROBE_POLL),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

impl Prober for Ffprobe {
    fn probe(&self, video: &Path) -> Option<MediaInfo> {
        let mut child = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "format=duration:stream=codec_type,codec_name,width,height:stream_tags=language",
                "-of",
                "json",
            ])
            .arg(video)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        // Read while waiting: a full pipe would block ffprobe.
        let mut stdout = child.stdout.take()?;
        let reader = thread::spawn(move || {
            let mut text = String::new();
            stdout.read_to_string(&mut text).map(|_| text)
        });
        let status = wait_within(&mut child, PROBE_TIMEOUT)?;
        let text = reader.join().ok()?.ok()?;
        if !status.success() {
            return None;
        }
        parse_ffprobe(&text).ok()
    }
}

/// A video to probe, with what identifies its version in the cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Video {
    /// The file.
    pub path: PathBuf,
    /// Its size in bytes.
    pub size: u64,
    /// Its modification time.
    pub modified: SystemTime,
}

impl Video {
    /// Read the size and time of `path`.
    ///
    /// # Errors
    ///
    /// The I/O error of reading its metadata.
    pub fn at(path: &Path) -> io::Result<Self> {
        let metadata = fs::metadata(path)?;
        Ok(Self {
            path: path.to_path_buf(),
            size: metadata.len(),
            modified: metadata.modified()?,
        })
    }

    fn modified_seconds(&self) -> u64 {
        self.modified
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |duration| duration.as_secs())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CacheEntry {
    size: u64,
    modified: u64,
    info: MediaInfo,
}

/// Probe results by path, valid while size and time are unchanged.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeCache {
    version: u32,
    entries: HashMap<String, CacheEntry>,
}

impl ProbeCache {
    /// Load the cache; a missing, corrupt or older file gives an empty one.
    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<Self>(&text).ok())
            .filter(|cache| cache.version == CACHE_VERSION)
            .unwrap_or_else(|| Self {
                version: CACHE_VERSION,
                entries: HashMap::new(),
            })
    }

    /// Write the cache, creating its folder.
    ///
    /// # Errors
    ///
    /// The I/O error of writing the file.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(path, serde_json::to_string(self).map_err(io::Error::other)?)
    }

    fn get(&self, video: &Video) -> Option<&MediaInfo> {
        self.entries
            .get(&video.path.display().to_string())
            .filter(|entry| entry.size == video.size && entry.modified == video.modified_seconds())
            .map(|entry| &entry.info)
    }

    fn insert(&mut self, video: &Video, info: MediaInfo) {
        let entry = CacheEntry {
            size: video.size,
            modified: video.modified_seconds(),
            info,
        };
        self.entries.insert(video.path.display().to_string(), entry);
    }
}

/// Probe every video not in the cache, in parallel, and return the facts of
/// all those that could be read; the cache is updated.
pub fn probe_all(
    prober: &impl Prober,
    cache: &mut ProbeCache,
    videos: &[Video],
) -> HashMap<PathBuf, MediaInfo> {
    let mut results: HashMap<PathBuf, MediaInfo> = HashMap::new();
    let mut missing = Vec::new();
    for video in videos {
        match cache.get(video) {
            Some(info) => {
                results.insert(video.path.clone(), info.clone());
            }
            None => missing.push(video),
        }
    }
    let workers = thread::available_parallelism()
        .map_or(1, std::num::NonZero::get)
        .min(MAX_WORKERS)
        .min(missing.len());
    let next = AtomicUsize::new(0);
    let found = Mutex::new(Vec::new());
    thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some(video) = missing.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Some(info) = prober.probe(&video.path) {
                        found
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .push(((*video).clone(), info));
                    }
                }
            });
        }
    });
    for (video, info) in found
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
    {
        cache.insert(&video, info.clone());
        results.insert(video.path, info);
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANDY: &str = r#"{
        "streams": [
            {"codec_name": "h264", "codec_type": "video", "width": 1912, "height": 800, "tags": {"language": "eng"}},
            {"codec_name": "ac3", "codec_type": "audio", "tags": {"language": "eng"}},
            {"codec_name": "subrip", "codec_type": "subtitle", "tags": {"language": "fre", "title": "Français"}}
        ],
        "format": {"duration": "7270.688000"}
    }"#;

    #[test]
    fn parses_ffprobe_json() {
        let info = parse_ffprobe(MANDY).unwrap();
        assert_eq!(info.duration_seconds, Some(7_270));
        assert_eq!(info.video_codec.as_deref(), Some("h264"));
        assert_eq!(info.resolution().as_deref(), Some("1080p"));
        assert_eq!(info.audio_languages, ["eng"]);
        assert_eq!(info.subtitle_languages, ["fre"]);
        assert_eq!(info.duration(), Some(Duration::from_secs(7_270)));
    }

    #[test]
    fn tolerates_missing_fields() {
        let info = parse_ffprobe(r#"{"streams": [{"codec_type": "audio"}]}"#).unwrap();
        assert_eq!(info.audio_languages, [""]);
        assert_eq!(info.resolution(), None);
        assert!(parse_ffprobe("not json").is_err());
    }

    #[test]
    fn labels_resolutions_by_width() {
        let at = |width, height| MediaInfo {
            width: Some(width),
            height: Some(height),
            ..MediaInfo::default()
        };
        assert_eq!(at(3_840, 1_600).resolution().as_deref(), Some("2160p"));
        assert_eq!(at(1_280, 534).resolution().as_deref(), Some("720p"));
        assert_eq!(at(720, 576).resolution().as_deref(), Some("576p"));
    }

    /// Counts its calls; files named `bad*` cannot be read.
    struct FakeProber(AtomicUsize);

    impl Prober for FakeProber {
        fn probe(&self, video: &Path) -> Option<MediaInfo> {
            self.0.fetch_add(1, Ordering::Relaxed);
            let name = video.file_name()?.to_string_lossy();
            (!name.starts_with("bad")).then(|| MediaInfo {
                video_codec: Some(name.into_owned()),
                ..MediaInfo::default()
            })
        }
    }

    fn video(name: &str, size: u64) -> Video {
        Video {
            path: PathBuf::from(name),
            size,
            modified: SystemTime::UNIX_EPOCH,
        }
    }

    #[test]
    fn probes_in_parallel_and_reuses_the_cache() {
        let prober = FakeProber(AtomicUsize::new(0));
        let mut cache = ProbeCache::default();
        let videos: Vec<Video> = (0..20)
            .map(|index| video(&format!("v{index}.mkv"), 1))
            .chain([video("bad.mkv", 1)])
            .collect();
        let first = probe_all(&prober, &mut cache, &videos);
        assert_eq!(first.len(), 20);
        assert_eq!(prober.0.load(Ordering::Relaxed), 21);
        let second = probe_all(&prober, &mut cache, &videos);
        assert_eq!(second, first);
        assert_eq!(
            prober.0.load(Ordering::Relaxed),
            22,
            "only the unreadable file is found again"
        );
        let changed = [video("v1.mkv", 2)];
        probe_all(&prober, &mut cache, &changed);
        assert_eq!(
            prober.0.load(Ordering::Relaxed),
            23,
            "a changed size is found again"
        );
    }

    #[test]
    fn saves_and_loads_the_cache() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("filmdash").join("probe-cache.json");
        let mut cache = ProbeCache::load(&path);
        cache.insert(&video("a.mkv", 5), parse_ffprobe(MANDY).unwrap());
        cache.save(&path).unwrap();
        assert_eq!(ProbeCache::load(&path), cache);
        fs::write(&path, "{corrupt").unwrap();
        assert!(ProbeCache::load(&path).entries.is_empty());
    }

    #[test]
    fn reads_video_metadata() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.mkv");
        fs::write(&path, b"1234").unwrap();
        assert_eq!(Video::at(&path).unwrap().size, 4);
    }
}
