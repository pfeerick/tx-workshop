// SPDX-License-Identifier: GPL-3.0-or-later

//! The computer's own speakers.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    BufferSize, Device, Error, ErrorKind, FromSample, Host, SampleFormat, SizedSample, StreamConfig,
};

use crate::player::{Lost, Output, Status, Stream};
use crate::render::Renderer;

/// How often the speakers ask for sound on Linux, in times a second. Left alone,
/// some systems there ask only a few times a second, which delays every sound.
const LINUX_CALLS: u32 = 50;

pub struct Speakers;

impl Output for Speakers {
    fn open(
        &mut self,
        make: &dyn Fn(u32) -> Renderer,
        lost: Lost,
    ) -> Result<Box<dyn Stream>, Status> {
        // `cpal::default_host` panics if there is none.
        let system = cpal::available_hosts().into_iter().next();
        let host = cpal::host_from_id(system.ok_or(Status::NoDevice)?)?;
        let device = host.default_output_device().ok_or(Status::NoDevice)?;
        let usual = device
            .default_output_config()
            .map_err(|error| match has_no_output(&host) {
                true => Status::NoDevice,
                false => error.into(),
            })?;
        let format = usual.sample_format();
        let mut config = usual.config();
        if cfg!(target_os = "linux") {
            config.buffer_size = BufferSize::Fixed(config.sample_rate / LINUX_CALLS);
            if let Ok(stream) = open(&device, config, format, make, &lost) {
                return Ok(stream);
            }
            config.buffer_size = BufferSize::Default;
        }
        open(&device, config, format, make, &lost)
    }
}

/// A Mac without speakers seems to have some, but they don't work.
fn has_no_output(host: &Host) -> bool {
    cfg!(target_os = "macos")
        && (host.output_devices()).is_ok_and(|mut devices| devices.next().is_none())
}

impl From<Error> for Status {
    fn from(error: Error) -> Self {
        match error.kind() {
            ErrorKind::DeviceNotAvailable | ErrorKind::HostUnavailable => Status::NoDevice,
            _ => Status::Failed(error.to_string()),
        }
    }
}

fn open(
    device: &Device,
    config: StreamConfig,
    format: SampleFormat,
    make: &dyn Fn(u32) -> Renderer,
    lost: &Lost,
) -> Result<Box<dyn Stream>, Status> {
    match format {
        SampleFormat::I8 => open_as::<i8>(device, config, make, lost),
        SampleFormat::I16 => open_as::<i16>(device, config, make, lost),
        SampleFormat::I24 => open_as::<cpal::I24>(device, config, make, lost),
        SampleFormat::I32 => open_as::<i32>(device, config, make, lost),
        SampleFormat::U8 => open_as::<u8>(device, config, make, lost),
        SampleFormat::U16 => open_as::<u16>(device, config, make, lost),
        SampleFormat::U24 => open_as::<cpal::U24>(device, config, make, lost),
        SampleFormat::U32 => open_as::<u32>(device, config, make, lost),
        SampleFormat::F32 => open_as::<f32>(device, config, make, lost),
        SampleFormat::F64 => open_as::<f64>(device, config, make, lost),
        other => Err(Status::Failed(format!(
            "They want sound as {other}, which this app can't make."
        ))),
    }
}

fn open_as<T: SizedSample + FromSample<f32>>(
    device: &Device,
    config: StreamConfig,
    make: &dyn Fn(u32) -> Renderer,
    lost: &Lost,
) -> Result<Box<dyn Stream>, Status> {
    let channels = usize::from(config.channels).max(1);
    let mut renderer = make(config.sample_rate);
    let lost = lost.clone();
    let stream = device.build_output_stream(
        config,
        move |samples: &mut [T], _| {
            samples.fill(T::from_sample(0.));
            renderer.render(samples.len() / channels, |place, sample| {
                // Left and right. Others, such as a subwoofer, stay silent.
                let start = place * channels;
                samples[start..start + channels.min(2)].fill(T::from_sample(sample));
            });
        },
        move |error| match error.kind() {
            // The sound goes on by itself after these.
            ErrorKind::Xrun | ErrorKind::RealtimeDenied => {}
            // On a Mac it does after `DeviceChanged` too, but with the quality of
            // the speakers before, which can be a headset's.
            _ => lost(error.to_string()),
        },
        None,
    )?;
    Ok(Box::new(OpenSpeakers {
        stream,
        rate: config.sample_rate,
    }))
}

struct OpenSpeakers {
    stream: cpal::Stream,
    rate: u32,
}

impl Stream for OpenSpeakers {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn play(&self) -> Result<(), Status> {
        Ok(self.stream.play()?)
    }

    fn pause(&self) -> bool {
        // On Linux, this can end the sound for good with some systems, and
        // playing silence doesn't keep the computer awake there.
        !cfg!(target_os = "linux") && self.stream.pause().is_ok()
    }
}

/// Stands in for the function of macOS 14.2 and newer that ends a recording of
/// what the computer plays. cpal contains a call to it, and without this the
/// whole app wouldn't start on older ones. The call is never made, because the
/// app records nothing.
#[cfg(target_os = "macos")]
#[unsafe(no_mangle)]
extern "C-unwind" fn AudioHardwareDestroyProcessTap(_recording: u32) -> i32 {
    0
}
