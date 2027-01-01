use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::mpsc;
use std::time::Duration;

use image::DynamicImage;
use image::metadata::Orientation;
use libwayshot::WayshotConnection;
use libwayshot::reexport::Transform;
use wayland_client::Connection;

type WayshotError = Box<dyn std::error::Error + Send + Sync>;

/// One wayshot call, handshake and grab, ends within this. The KDE direct
/// grab has the same limit.
const CALL_LIMIT: Duration = Duration::from_secs(2);

/// How often the start-up probe takes its test grab before it gives up, and
/// the pause between two of them.
const PROBE_TRIES: u32 = 3;
const PROBE_PAUSE: Duration = Duration::from_millis(500);

pub fn is_available() -> bool {
    std::env::var("WAYLAND_DISPLAY").is_ok()
}

/// Real availability probe (R5-1, R1-2): a set `WAYLAND_DISPLAY` alone is intent,
/// not availability, so we cheap-check the env first, then connect and take one
/// real screenshot of the first output, which is discarded. Connection work runs
/// on the blocking pool (Send-safe error), same shape as `x11::probe`.
///
/// Requiring outputs alone is not enough: KDE Plasma exposes wl_outputs but no
/// wlroots screencopy (or ext image copy) protocol, so an output check passed
/// there and every real capture then failed with "Cannot find required wayland
/// protocol". A test screenshot fails on KDE instead, so auto-detect falls
/// through to the desktop portal. Each test grab uses its own short-lived
/// connection (see `with_wayshot`).
///
/// The answer picks the capture route for the whole run, so a grab that failed
/// for a reason that can pass is tried again (see `probe_with`).
pub async fn probe() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    if !is_available() {
        return Err("WAYLAND_DISPLAY not set".into());
    }
    probe_with(|| async { tokio::task::spawn_blocking(test_grab).await? }).await
}

/// Takes the first output's picture and drops it.
fn test_grab() -> Result<(), WayshotError> {
    with_wayshot(|wayshot| {
        let output = wayshot
            .get_all_outputs()
            .first()
            .ok_or("Wayland probe: no outputs")?;
        wayshot
            .screenshot_single_output(output, false)
            .map_err(describe)?;
        Ok(())
    })
}

/// Runs `grab` up to [`PROBE_TRIES`] times. A desktop without the protocol
/// ([`Unsupported`]) will not grow one, so that answer is final at once.
async fn probe_with<F>(mut grab: impl FnMut() -> F) -> Result<(), WayshotError>
where
    F: Future<Output = Result<(), WayshotError>>,
{
    let mut tries = 1;
    loop {
        match grab().await {
            Err(err) if tries < PROBE_TRIES && !err.is::<Unsupported>() => {
                tracing::info!(error = %err, tries, "wayshot test grab failed; trying again");
            }
            answer => return answer,
        }
        tries += 1;
        tokio::time::sleep(PROBE_PAUSE).await;
    }
}

/// The compositor does not have a protocol wayshot needs.
#[derive(Debug)]
struct Unsupported(String);

impl std::fmt::Display for Unsupported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unsupported {}

// libwayshot's ProtocolNotFound prints only "Cannot find required wayland
// protocol" and drops which one, so add the name and what it means for the
// user (shown by the setup screen and "Capture now").
fn describe(err: libwayshot::Error) -> WayshotError {
    match err {
        libwayshot::Error::ProtocolNotFound(name) => Unsupported(format!(
            "this desktop does not support wlroots screenshots (missing Wayland protocol {name}); \
             use the desktop portal instead (STAT_TRACKER_CAPTURE=portal)"
        ))
        .into(),
        other => other.into(),
    }
}

pub fn list_outputs() -> Result<Vec<String>, Box<dyn std::error::Error>> {
    with_wayshot(|wayshot| {
        let outputs = wayshot.get_all_outputs();
        Ok(outputs.iter().map(|o| o.name.clone()).collect())
    })
    .map_err(|e| -> Box<dyn std::error::Error> { e })
}

/// Output names and logical rectangles (xdg-output), for cropping portal
/// screenshots. KDE serves these even without screencopy.
pub(crate) fn output_rects()
-> Result<Vec<super::geom::OutputRect>, Box<dyn std::error::Error + Send + Sync>> {
    with_wayshot(|wayshot| {
        Ok(wayshot
            .get_all_outputs()
            .iter()
            .map(|o| {
                let r = o.logical_region.inner;
                let (real_width, real_height) = real_size(o);
                super::geom::OutputRect {
                    name: o.name.clone(),
                    x: r.position.x,
                    y: r.position.y,
                    width: r.size.width,
                    height: r.size.height,
                    real_width,
                    real_height,
                }
            })
            .collect())
    })
}

/// An output's real pixel size as it shows on screen: the mode size, with
/// width and height swapped for a rotated output. Falls back to the logical
/// size when the compositor sent no mode.
fn real_size(output: &libwayshot::output::OutputInfo) -> (u32, u32) {
    let mode = output.physical_size;
    if mode.width == 0 || mode.height == 0 {
        let logical = output.logical_region.inner.size;
        return (logical.width, logical.height);
    }
    match output.transform {
        Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270 => {
            (mode.height, mode.width)
        }
        _ => (mode.width, mode.height),
    }
}

/// `img` as it shows on screen. The compositor hands over an output's picture
/// as the panel scans it out, and libwayshot turns only its region grabs.
///
/// `transform` flips first and then turns counter-clockwise, so undoing it
/// turns clockwise first and then flips. `shown` is the size on screen
/// ([`real_size`]): a quarter-turned picture that already has it is upright.
fn upright(mut img: DynamicImage, transform: Transform, shown: (u32, u32)) -> DynamicImage {
    let undo = match transform {
        Transform::_90 => Orientation::Rotate90,
        Transform::_180 => Orientation::Rotate180,
        Transform::_270 => Orientation::Rotate270,
        Transform::Flipped => Orientation::FlipHorizontal,
        Transform::Flipped90 => Orientation::Rotate90FlipH,
        Transform::Flipped180 => Orientation::FlipVertical,
        Transform::Flipped270 => Orientation::Rotate270FlipH,
        _ => return img,
    };
    let quarter_turn = matches!(
        transform,
        Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270
    );
    if quarter_turn && shown.0 != shown.1 && (img.width(), img.height()) == shown {
        return img;
    }
    img.apply_orientation(undo);
    img
}

// One Wayshot connection per call, dropped when the call returns.
//
// libwayshot 0.7 creates a wl_shm pool and buffer (backed by a memfd) for
// every screenshot. On a long-lived connection the compositor kept those
// mappings alive: on niri a 2 hour session held about 8.7 GB of
// /memfd:libwayshot shmem across roughly 1,850 memfds owned by the tracker.
// Closing the connection makes the compositor free every object the client
// created, so a fresh connection per capture keeps compositor memory flat.
// The extra handshake costs a few milliseconds per capture.
fn with_wayshot<T>(
    f: impl FnOnce(&WayshotConnection) -> Result<T, WayshotError>,
) -> Result<T, WayshotError> {
    with_wayshot_on(Connection::connect_to_env()?, CALL_LIMIT, f)
}

/// [`with_wayshot`] on a given connection, ended after `limit`.
///
/// libwayshot 0.7.3 blocks without a limit: it waits for "buffer done" and
/// does not look at a "failed" that comes instead. The thread cannot be
/// stopped from outside, but every wait in it reads the Wayland socket, so
/// closing that socket ends the call and frees the thread.
fn with_wayshot_on<T>(
    conn: Connection,
    limit: Duration,
    f: impl FnOnce(&WayshotConnection) -> Result<T, WayshotError>,
) -> Result<T, WayshotError> {
    let socket = UnixStream::from(conn.backend().poll_fd().try_clone_to_owned()?);
    let (done, waiting) = mpsc::channel::<()>();
    std::thread::scope(|scope| {
        let watch = scope.spawn(move || {
            let late = waiting.recv_timeout(limit) == Err(mpsc::RecvTimeoutError::Timeout);
            if late {
                let _ = socket.shutdown(Shutdown::Both);
            }
            late
        });
        let result = WayshotConnection::from_connection(conn)
            .map_err(describe)
            .and_then(|wayshot| f(&wayshot));
        drop(done);
        let late = watch.join().unwrap_or(false);
        let result = match result {
            Err(_) if late => Err(format!(
                "the compositor did not answer a screenshot request in {} s",
                limit.as_secs_f32()
            )
            .into()),
            other => other,
        };
        if let Err(ref err) = result {
            tracing::warn!(error = %err, "wayshot call failed");
        }
        result
    })
}

pub async fn capture_with_output(
    output_name: Option<&str>,
) -> Result<DynamicImage, Box<dyn std::error::Error + Send + Sync>> {
    let target = output_name.map(|s| s.to_string());
    tokio::task::spawn_blocking(move || {
        // The whole grab runs on this blocking thread, so its thread CPU
        // (connect, screencopy, convert) is the capture's CPU.
        let cpu_started = crate::perf::thread_cpu();
        let result = with_wayshot(|wayshot| {
            let outputs = wayshot.get_all_outputs();
            if outputs.is_empty() {
                return Err("no Wayland outputs found".into());
            }

            let output = if let Some(ref name) = target {
                outputs.iter().find(|o| o.name == *name).ok_or_else(|| {
                    let available: Vec<_> = outputs.iter().map(|o| o.name.as_str()).collect();
                    Box::<dyn std::error::Error + Send + Sync>::from(format!(
                        "output '{}' not found: available: {}",
                        name,
                        available.join(", ")
                    ))
                })?
            } else {
                // Auto: the external monitor, then the largest (see
                // `auto_output_index`). One output is that output, as before.
                let index = super::geom::auto_output_index(outputs.iter().map(|o| {
                    let (w, h) = real_size(o);
                    (o.name.as_str(), u64::from(w) * u64::from(h))
                }))
                .ok_or_else(|| {
                    Box::<dyn std::error::Error + Send + Sync>::from("no Wayland outputs found")
                })?;
                &outputs[index]
            };

            tracing::debug!(output = %output.name, "capturing");
            let img = wayshot
                .screenshot_single_output(output, false)
                .map_err(describe)?;
            let img = upright(img, output.transform, real_size(output));
            tracing::debug!(
                output = %output.name,
                width = img.width(),
                height = img.height(),
                "screen captured via libwayshot"
            );
            Ok(img)
        });
        if result.is_ok() {
            crate::perf::record_cpu(
                crate::perf::Stage::Capture,
                crate::perf::thread_cpu().saturating_sub(cpu_started),
            );
        }
        result
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_protocol_error_names_the_protocol_and_the_portal() {
        let err = describe(libwayshot::Error::ProtocolNotFound(
            "ZwlrScreencopyManagerV1".to_string(),
        ))
        .to_string();
        assert!(err.contains("ZwlrScreencopyManagerV1"), "{err}");
        assert!(err.contains("STAT_TRACKER_CAPTURE=portal"), "{err}");
    }

    #[test]
    fn other_errors_keep_their_libwayshot_text() {
        let err = describe(libwayshot::Error::NoOutputs).to_string();
        assert_eq!(err, "no outputs supplied");
    }

    /// A compositor that takes the connection and never answers: the call
    /// ends at the limit and its thread is free again. Run on a thread, so
    /// that without a limit this fails instead of hanging.
    #[test]
    fn a_call_with_no_answer_ends_at_the_limit() {
        let (client, _silent_compositor) = UnixStream::pair().unwrap();
        let conn = Connection::from_socket(client).unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = with_wayshot_on(conn, Duration::from_millis(100), |_| Ok(()));
            let _ = tx.send(result.map_err(|e| e.to_string()));
        });
        let result = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("the call never ended");
        let err = result.unwrap_err();
        assert!(err.contains("did not answer"), "{err}");
    }

    /// Runs `probe_with` on scripted answers. Returns its result and how many
    /// grabs it took.
    async fn probe_script(
        answers: impl IntoIterator<Item = Result<(), WayshotError>>,
    ) -> (Result<(), WayshotError>, usize) {
        let mut answers = answers.into_iter();
        let mut grabs = 0;
        let result = probe_with(|| {
            grabs += 1;
            let answer = answers.next().expect("one grab too many");
            async move { answer }
        })
        .await;
        (result, grabs)
    }

    #[tokio::test(start_paused = true)]
    async fn one_failed_test_grab_does_not_decide_the_route() {
        let (result, grabs) = probe_script([Err("no outputs".into()), Ok(())]).await;
        assert!(result.is_ok());
        assert_eq!(grabs, 2);
    }

    #[tokio::test(start_paused = true)]
    async fn the_probe_gives_up_after_its_tries() {
        let failed = (0..PROBE_TRIES).map(|_| Err("no outputs".into()));
        let (result, grabs) = probe_script(failed).await;
        assert!(result.is_err());
        assert_eq!(grabs, PROBE_TRIES as usize);
    }

    /// KDE and GNOME answer this at every start: no pause there.
    #[tokio::test(start_paused = true)]
    async fn a_missing_protocol_is_not_tried_again() {
        let missing = describe(libwayshot::Error::ProtocolNotFound("x".to_string()));
        let started = tokio::time::Instant::now();
        let (result, grabs) = probe_script([Err(missing)]).await;
        assert!(result.is_err());
        assert_eq!(grabs, 1);
        assert_eq!(started.elapsed(), Duration::ZERO);
    }

    /// A 3x2 picture with every pixel different.
    fn on_screen() -> DynamicImage {
        image::RgbaImage::from_fn(3, 2, |x, y| image::Rgba([x as u8, y as u8, 7, 255])).into()
    }

    #[test]
    fn a_rotated_outputs_picture_comes_out_upright() {
        // wl_output's transforms: the flip, then the turns, each 90 degrees
        // counter-clockwise, which is `rotate270` here.
        for (transform, flip, turns) in [
            (Transform::Normal, false, 0),
            (Transform::_90, false, 1),
            (Transform::_180, false, 2),
            (Transform::_270, false, 3),
            (Transform::Flipped, true, 0),
            (Transform::Flipped90, true, 1),
            (Transform::Flipped180, true, 2),
            (Transform::Flipped270, true, 3),
        ] {
            let mut sent = on_screen();
            if flip {
                sent = sent.fliph();
            }
            for _ in 0..turns {
                sent = sent.rotate270();
            }
            assert_eq!(
                upright(sent, transform, (3, 2)),
                on_screen(),
                "{transform:?}"
            );
        }
    }

    #[test]
    fn a_picture_already_upright_is_not_turned_again() {
        assert_eq!(upright(on_screen(), Transform::_90, (3, 2)), on_screen());
    }
}
