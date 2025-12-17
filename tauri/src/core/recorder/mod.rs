use ffmpeg_next as ffmpeg;
use scap::{
    capturer::{Capturer, Options},
    frame::Frame,
};
use std::time::{Duration, Instant};

pub struct Recorder {}

impl Recorder {
    pub fn check_restrictions() -> Option<String> {
        if !scap::is_supported() {
            return Some("Unsupported platform".to_string());
        }
        if !scap::has_permission() && !scap::request_permission() {
            return Some("Permission denied.".to_string());
        }
        None
    }

    pub fn get_recording_targets() -> Result<(), String> {
        if let Some(msg) = Self::check_restrictions() {
            return Err(msg);
        }
        let targets = scap::get_all_targets();
        for target in targets {
            println!("{:?}", target)
        }
        Ok(())
    }

    pub fn start_recording() -> Result<(), String> {
        if let Some(msg) = Self::check_restrictions() {
            return Err(msg);
        }
        let mut capturer = Capturer::build(Options {
            fps: 120,
            target: None,
            show_cursor: true,
            show_highlight: true,
            excluded_targets: None,
            output_type: scap::frame::FrameType::BGRAFrame,
            output_resolution: scap::capturer::Resolution::_1080p,
            crop_area: None,
            ..Default::default()
        })
        .unwrap();

        capturer.start_capture();

        println!("{:?}", capturer.get_output_frame_size());

        ffmpeg::init().map_err(|e| e.to_string())?;
        let width = 1920;
        let height = 1080;
        let fps = 30;

        let mut output = ffmpeg::format::output("output.mp4").map_err(|e| e.to_string())?;

        let codec = ffmpeg::encoder::find(ffmpeg::codec::Id::H264)
            .ok_or("H264 encoder not found".to_string())?;
        let mut stream = output.add_stream(codec).map_err(|e| e.to_string())?;

        let mut encoder = {
            let mut context = ffmpeg::codec::context::Context::new();
            let mut enc = context.encoder().video().map_err(|e| e.to_string())?;
            enc.set_width(width);
            enc.set_height(height);
            enc.set_format(ffmpeg::format::Pixel::YUV420P);
            enc.set_time_base((1, fps));

            if output
                .format()
                .flags()
                .contains(ffmpeg::format::flag::Flags::GLOBAL_HEADER)
            {
                enc.set_flags(ffmpeg::codec::flag::Flags::GLOBAL_HEADER);
            }

            enc.open_as(codec).map_err(|e| e.to_string())?;
            enc
        };

        stream.set_parameters(&encoder);
        output.write_header().map_err(|e| e.to_string())?;

        let mut scaler = ffmpeg::software::scaling::Context::get(
            ffmpeg::format::Pixel::BGRA,
            width,
            height,
            ffmpeg::format::Pixel::YUV420P,
            width,
            height,
            ffmpeg::software::scaling::Flags::BILINEAR,
        )
        .map_err(|e| e.to_string())?;

        let start = Instant::now();
        let mut pts: i64 = 0;
        let mut packet = ffmpeg::Packet::empty();

        while start.elapsed() < Duration::from_secs(10) {
            if let Ok(frame_enum) = capturer.get_next_frame() {
                if let Frame::BGRA(frame) = frame_enum {
                    let bgra: &[u8] = &frame.data;

                    // Input frame
                    let mut input =
                        ffmpeg::frame::Video::new(ffmpeg::format::Pixel::BGRA, width, height);
                    input.data_mut(0).copy_from_slice(bgra);
                    input.set_pts(Some(pts));

                    // Scale to YUV420P
                    let mut yuv =
                        ffmpeg::frame::Video::new(ffmpeg::format::Pixel::YUV420P, width, height);
                    scaler.run(&input, &mut yuv).map_err(|e| e.to_string())?;

                    // Send to encoder
                    encoder.send_frame(&yuv).map_err(|e| e.to_string())?;

                    // Receive packets and write immediately
                    while encoder.receive_packet(&mut packet).is_ok() {
                        packet.set_stream(stream.index());
                        packet.rescale_ts(encoder.time_base(), stream.time_base());
                        packet
                            .write_interleaved(&mut output)
                            .map_err(|e| e.to_string())?;
                    }

                    pts += 1;
                }
            }
        }

        encoder.send_eof().map_err(|e| e.to_string())?;
        while encoder.receive_packet(&mut packet).is_ok() {
            packet.set_stream(stream.index());
            packet.rescale_ts(encoder.time_base(), stream.time_base());
            packet
                .write_interleaved(&mut output)
                .map_err(|e| e.to_string())?;
        }

        output.write_trailer().map_err(|e| e.to_string())?;
        capturer.stop_capture();

        println!("Recording saved to output.mp4");
        Ok(())
    }
}
