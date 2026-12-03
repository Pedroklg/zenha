//! Command-line arguments, with no external dependencies.

use std::path::PathBuf;
use std::time::Duration;

use zenha_core::{P2pTiming, ShareAudioSource, VideoCodec};

pub const USAGE: &str = "uso:
  zenha-e2e run [--filter nome[,nome...]] [--list] [--repo-root CAMINHO]
  zenha-e2e bot --name NOME --token-url URL --invite CODIGO [--tone HZ] [--amplitude A] [--test-pattern] [--test-pattern-size LxA] [--video-codec vp9|h264|av1] [--p2p on|off] [--p2p-cooldown-ms MS] [--p2p-retry-initial-ms MS] [--p2p-retry-max-ms MS] [--share-audio target|off|PID]

Sem --filter, cenários marcados como [opt-in] em --list ficam de fora; use --filter para rodá-los.";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RunArgs {
    pub filters: Vec<String>,
    pub list: bool,
    pub allow_non_windows: bool,
    pub repo_root: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BotArgs {
    pub name: String,
    pub token_url: String,
    pub invite: String,
    pub tone_hz: Option<f64>,
    pub amplitude: f64,
    pub test_pattern: bool,
    pub test_pattern_size: Option<(u32, u32)>,
    pub video_codec: VideoCodec,
    /// `None` leaves the P2P share to `ZENHA_P2P`, like the client.
    pub p2p: Option<bool>,
    pub p2p_timing: Option<P2pTiming>,
    pub share_audio: ShareAudioSource,
    pub allow_non_windows: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Cli {
    Run(RunArgs),
    Bot(BotArgs),
    /// Internal: plays a tone on a third output device until stdin closes.
    SideTone {
        hz: f64,
        amplitude: f64,
    },
    Help,
}

fn value<'a>(args: &mut impl Iterator<Item = &'a String>, flag: &str) -> Result<String, String> {
    args.next()
        .cloned()
        .ok_or_else(|| format!("{flag} needs a value"))
}

fn number(text: &str, flag: &str) -> Result<f64, String> {
    text.parse()
        .map_err(|_| format!("{flag}: {text:?} is not a number"))
}

fn millis(text: &str, flag: &str) -> Result<Duration, String> {
    text.parse::<u64>()
        .map(Duration::from_millis)
        .map_err(|_| format!("{flag}: {text:?} is not a millisecond count"))
}

pub fn parse(args: &[String]) -> Result<Cli, String> {
    let mut iter = args.iter();
    match iter.next().map(String::as_str) {
        None | Some("help" | "--help" | "-h") => Ok(Cli::Help),
        Some("run") => parse_run(iter),
        Some("bot") => parse_bot(iter),
        Some("side-tone") => {
            let (mut hz, mut amplitude) = (880.0, 0.05);
            while let Some(flag) = iter.next() {
                match flag.as_str() {
                    "--hz" => hz = number(&value(&mut iter, "--hz")?, "--hz")?,
                    "--amplitude" => {
                        amplitude = number(&value(&mut iter, "--amplitude")?, "--amplitude")?;
                    }
                    other => return Err(format!("unknown option {other:?} for side-tone")),
                }
            }
            Ok(Cli::SideTone { hz, amplitude })
        }
        Some(other) => Err(format!("unknown command {other:?}")),
    }
}

fn parse_run<'a>(mut iter: impl Iterator<Item = &'a String>) -> Result<Cli, String> {
    let mut run = RunArgs::default();
    while let Some(flag) = iter.next() {
        match flag.as_str() {
            "--filter" => {
                let list = value(&mut iter, "--filter")?;
                run.filters.extend(
                    list.split(',')
                        .map(str::trim)
                        .filter(|name| !name.is_empty())
                        .map(str::to_owned),
                );
            }
            "--list" => run.list = true,
            "--allow-non-windows" => run.allow_non_windows = true,
            "--repo-root" => run.repo_root = Some(PathBuf::from(value(&mut iter, "--repo-root")?)),
            other => return Err(format!("unknown option {other:?} for run")),
        }
    }
    Ok(Cli::Run(run))
}

fn parse_size(text: &str) -> Result<(u32, u32), String> {
    let (w, h) = text
        .split_once(['x', 'X'])
        .ok_or_else(|| format!("--test-pattern-size: {text:?} must be WxH"))?;
    let width = w
        .parse()
        .map_err(|_| format!("--test-pattern-size: invalid width {w:?}"))?;
    let height = h
        .parse()
        .map_err(|_| format!("--test-pattern-size: invalid height {h:?}"))?;
    Ok((width, height))
}

fn parse_bot<'a>(mut iter: impl Iterator<Item = &'a String>) -> Result<Cli, String> {
    let (mut name, mut token_url, mut invite) = (None, None, None);
    let mut bot = BotArgs {
        name: String::new(),
        token_url: String::new(),
        invite: String::new(),
        tone_hz: None,
        amplitude: crate::detect::TONE_AMPLITUDE,
        test_pattern: false,
        test_pattern_size: None,
        video_codec: VideoCodec::default(),
        p2p: None,
        p2p_timing: None,
        share_audio: ShareAudioSource::default(),
        allow_non_windows: false,
    };
    while let Some(flag) = iter.next() {
        match flag.as_str() {
            "--name" => name = Some(value(&mut iter, "--name")?),
            "--token-url" => token_url = Some(value(&mut iter, "--token-url")?),
            "--invite" => invite = Some(value(&mut iter, "--invite")?),
            "--tone" => bot.tone_hz = Some(number(&value(&mut iter, "--tone")?, "--tone")?),
            "--amplitude" => {
                bot.amplitude = number(&value(&mut iter, "--amplitude")?, "--amplitude")?;
            }
            "--test-pattern" => bot.test_pattern = true,
            "--test-pattern-size" => {
                bot.test_pattern_size =
                    Some(parse_size(&value(&mut iter, "--test-pattern-size")?)?);
            }
            "--video-codec" => {
                let raw = value(&mut iter, "--video-codec")?;
                bot.video_codec = raw.parse().map_err(|err| format!("--video-codec: {err}"))?;
            }
            "--p2p" => {
                bot.p2p = match value(&mut iter, "--p2p")?.as_str() {
                    "on" => Some(true),
                    "off" => Some(false),
                    other => return Err(format!("--p2p: {other:?} must be on or off")),
                };
            }
            "--p2p-cooldown-ms" => {
                let ms = millis(&value(&mut iter, "--p2p-cooldown-ms")?, "--p2p-cooldown-ms")?;
                bot.p2p_timing
                    .get_or_insert_with(P2pTiming::default)
                    .request_cooldown = ms;
            }
            "--p2p-retry-initial-ms" => {
                let ms = millis(
                    &value(&mut iter, "--p2p-retry-initial-ms")?,
                    "--p2p-retry-initial-ms",
                )?;
                bot.p2p_timing
                    .get_or_insert_with(P2pTiming::default)
                    .retry_backoff_initial = ms;
            }
            "--p2p-retry-max-ms" => {
                let ms = millis(
                    &value(&mut iter, "--p2p-retry-max-ms")?,
                    "--p2p-retry-max-ms",
                )?;
                bot.p2p_timing
                    .get_or_insert_with(P2pTiming::default)
                    .retry_backoff_max = ms;
            }
            "--share-audio" => {
                let raw = value(&mut iter, "--share-audio")?;
                bot.share_audio = raw.parse().map_err(|err| format!("--share-audio: {err}"))?;
            }
            "--allow-non-windows" => bot.allow_non_windows = true,
            other => return Err(format!("unknown option {other:?} for bot")),
        }
    }
    bot.name = name.ok_or("--name is required")?;
    bot.token_url = token_url.ok_or("--token-url is required")?;
    bot.invite = invite.ok_or("--invite is required")?;
    Ok(Cli::Bot(bot))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn run_accepts_filters_and_flags() {
        let parsed = parse(&args(&[
            "run",
            "--filter",
            "token, mute",
            "--filter",
            "chat",
            "--list",
        ]));
        assert_eq!(
            parsed,
            Ok(Cli::Run(RunArgs {
                filters: vec!["token".into(), "mute".into(), "chat".into()],
                list: true,
                ..RunArgs::default()
            }))
        );
        assert!(parse(&args(&["run", "--filter"])).is_err());
        assert!(parse(&args(&["run", "--nope"])).is_err());
    }

    #[test]
    fn bot_requires_name_url_and_invite() {
        let ok = parse(&args(&[
            "bot",
            "--name",
            "t",
            "--token-url",
            "http://x",
            "--invite",
            "c",
            "--tone",
            "1290",
            "--test-pattern",
        ]));
        match ok {
            Ok(Cli::Bot(bot)) => {
                assert_eq!(bot.name, "t");
                assert_eq!(bot.tone_hz, Some(1290.0));
                assert!(bot.test_pattern);
                assert!(!bot.allow_non_windows);
            }
            other => panic!("{other:?}"),
        }
        assert!(parse(&args(&["bot", "--name", "t"])).is_err());
        assert!(
            parse(&args(&[
                "bot",
                "--name",
                "t",
                "--token-url",
                "u",
                "--invite",
                "c",
                "--tone",
                "x"
            ]))
            .is_err()
        );
    }

    #[test]
    fn bot_parses_video_codec_and_test_pattern_size() {
        let ok = parse(&args(&[
            "bot",
            "--name",
            "t",
            "--token-url",
            "http://x",
            "--invite",
            "c",
            "--test-pattern",
            "--test-pattern-size",
            "1920x1080",
            "--video-codec",
            "av1",
            "--p2p",
            "off",
        ]));
        match ok {
            Ok(Cli::Bot(bot)) => {
                assert_eq!(bot.test_pattern_size, Some((1920, 1080)));
                assert_eq!(bot.video_codec, VideoCodec::Av1);
                assert_eq!(bot.p2p, Some(false));
            }
            other => panic!("{other:?}"),
        }
        assert!(
            parse(&args(&[
                "bot",
                "--name",
                "t",
                "--token-url",
                "http://x",
                "--invite",
                "c",
                "--video-codec",
                "vp8"
            ]))
            .is_err()
        );
        assert!(
            parse(&args(&[
                "bot",
                "--name",
                "t",
                "--token-url",
                "http://x",
                "--invite",
                "c",
                "--p2p",
                "maybe"
            ]))
            .is_err()
        );
        assert!(
            parse(&args(&[
                "bot",
                "--name",
                "t",
                "--token-url",
                "http://x",
                "--invite",
                "c",
                "--test-pattern-size",
                "1920"
            ]))
            .is_err()
        );
    }

    #[test]
    fn bot_parses_p2p_timing_and_share_audio_flags() {
        let ok = parse(&args(&[
            "bot",
            "--name",
            "t",
            "--token-url",
            "http://x",
            "--invite",
            "c",
            "--p2p-cooldown-ms",
            "1000",
            "--p2p-retry-initial-ms",
            "3000",
            "--p2p-retry-max-ms",
            "12000",
            "--share-audio",
            "4242",
        ]));
        match ok {
            Ok(Cli::Bot(bot)) => {
                assert_eq!(
                    bot.p2p_timing,
                    Some(P2pTiming {
                        request_cooldown: Duration::from_secs(1),
                        retry_backoff_initial: Duration::from_secs(3),
                        retry_backoff_max: Duration::from_secs(12),
                    })
                );
                assert_eq!(bot.share_audio, ShareAudioSource::Process(4242));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            parse(&args(&[
                "bot",
                "--name",
                "t",
                "--token-url",
                "http://x",
                "--invite",
                "c",
                "--share-audio",
                "off",
            ])),
            Ok(Cli::Bot(bot)) if bot.share_audio == ShareAudioSource::Off
        ));
        assert!(
            parse(&args(&[
                "bot",
                "--name",
                "t",
                "--token-url",
                "http://x",
                "--invite",
                "c",
                "--share-audio",
                "0",
            ]))
            .is_err()
        );
        assert!(
            parse(&args(&[
                "bot",
                "--name",
                "t",
                "--token-url",
                "http://x",
                "--invite",
                "c",
                "--p2p-cooldown-ms",
                "abc",
            ]))
            .is_err()
        );
    }

    #[test]
    fn help_and_unknown_commands() {
        assert_eq!(parse(&[]), Ok(Cli::Help));
        assert_eq!(parse(&args(&["--help"])), Ok(Cli::Help));
        assert!(parse(&args(&["fly"])).is_err());
    }
}
