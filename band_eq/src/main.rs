use anyhow::Result;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use ringbuf::{traits::*, HeapRb};
use std::net::UdpSocket;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::thread::{self, spawn};
use std::time::Duration;
use BandEqLib::{BandEq, BandEqGains};
use BandEqProtocol::GainPackage;

fn main() -> Result<()> {
    let host = cpal::default_host();

    let input_device = host
        .input_devices()?
        .find(|d| {
            d.description()
                .map(|desc| desc.name().contains("jp_dsp_in"))
                .unwrap_or(false)
        })
        .unwrap_or_else(|| {
            host.default_input_device()
                .expect("Kein Input-Device gefunden")
        });

    let output_device = host
        .default_output_device()
        .expect("Kein Output-Device gefunden");

    let sample_rate: u32 = 48_000;
    let channels: usize = 2;

    let stream_cfg = cpal::StreamConfig {
        channels: channels as u16,
        sample_rate,
        buffer_size: cpal::BufferSize::Fixed(256),
    };

    let rb = HeapRb::<f32>::new(sample_rate as usize * channels / 10);
    let (mut prod, mut cons) = rb.split();

    let initial_gains = BandEqGains {
        low: 6.0,
        mid: -6.0,
        high: -6.0,
    };
    let shared_gains = Arc::new(Mutex::new(initial_gains.clone()));
    let gains_audio = Arc::clone(&shared_gains);
    let server_gains = Arc::clone(&shared_gains);

    spawn(move || {
        let socket = UdpSocket::bind("127.0.0.1:9001").unwrap();
        let mut buf = [0u8; 64];
        loop {
            let (len, src) = socket.recv_from(&mut buf).unwrap();
            let raw_package = &buf[..len];

            match GainPackage::unpack(raw_package) {
                None => {}
                Some(GainPackage::Get { magic_byte, r_id }) => {
                    if magic_byte == 9 {
                        let gains_guard = server_gains.lock().unwrap();
                        let packet = GainPackage::GetReturn {
                            magic_byte,
                            r_id,
                            gain_high: gains_guard.high,
                            gain_low: gains_guard.low,
                            gain_mid: gains_guard.mid,
                        };
                        let buf = packet.pack();
                        socket.send_to(&buf[..], &src).unwrap();
                    }
                    println!("get {} {}", magic_byte, r_id);
                }
                Some(GainPackage::Set {
                         gain_mid,
                         magic_byte,
                         gain_high,
                         gain_low,
                     }) => {
                    if magic_byte == 9 {
                        let mut guard = server_gains.lock().unwrap();
                        *guard = BandEqGains {
                            low: gain_low,
                            mid: gain_mid,
                            high: gain_high,
                        };
                    }
                    println!(
                        "set {} Low: {}, Mid: {}, High: {}",
                        magic_byte, gain_low, gain_mid, gain_high
                    );
                }
                Some(GainPackage::GetReturn { .. }) => {}
            }
        }
    });

    let mut eq_left = BandEq::new(sample_rate as f32);
    let mut eq_right = BandEq::new(sample_rate as f32);
    let mut current_gains = initial_gains;
    eq_left.set_gains(current_gains.clone());
    eq_right.set_gains(current_gains.clone());

    let in_stream = input_device.build_input_stream(
        stream_cfg.clone(),
        move |data: &[f32], _| {
            let _ = prod.push_slice(data);
        },
        |err| eprintln!("Input stream error: {err}"),
        None,
    )?;

    let out_stream = output_device.build_output_stream(
        stream_cfg,
        move |data: &mut [f32], _| {
            if let Ok(guard) = gains_audio.try_lock() {
                if *guard != current_gains {
                    current_gains = guard.clone();
                    eq_left.set_gains(current_gains.clone());
                    eq_right.set_gains(current_gains.clone());
                }
            }

            let popped = cons.pop_slice(data);
            if popped < data.len() {
                data[popped..].fill(0.0);
            }

            for (i, sample) in data.iter_mut().enumerate() {
                if i % channels == 0 {
                    eq_left.process(sample);
                } else {
                    eq_right.process(sample);
                }
            }
        },
        |err| eprintln!("Output stream error: {err}"),
        None,
    )?;

    in_stream.play()?;
    out_stream.play()?;

    let running = Arc::new(AtomicBool::new(true));
    let r = Arc::clone(&running);
    ctrlc::set_handler(move || {
        r.store(false, Ordering::SeqCst);
    })?;
    while running.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(200));
    }

    Ok(())
}

#[cfg(test)]
mod test {
    use std::net::UdpSocket;
    use std::thread::spawn;
    use std::time::Duration;
    use BandEqProtocol::GainPackage;

    #[test]
    pub fn send_get_package() {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();

        let pkt = GainPackage::Get {
            magic_byte: 9,
            r_id: 8,
        };
        let bytes = pkt.pack();
        socket.send_to(&bytes, "127.0.0.1:9001").unwrap();

        let handle = spawn(move || {
            let mut buf = [0u8; 64];
            let (len, _) = socket.recv_from(&mut buf).unwrap();
            let raw_package = &buf[..len];
            GainPackage::unpack(raw_package)
        });

        let unpacked = handle.join().unwrap();
        match unpacked {
            Some(GainPackage::GetReturn {
                     magic_byte,
                     r_id,
                     gain_high,
                     gain_low,
                     gain_mid,
                 }) => {
                println!(
                    "get {} {} Low: {}, Mid: {}, High: {}",
                    magic_byte, r_id, gain_low, gain_mid, gain_high
                );
            }
            other => panic!("Unerwartetes oder leeres Paket: {:?}", other),
        }
    }

    #[test]
    pub fn send_set_package() {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let pkt = GainPackage::Set {
            magic_byte: 9,
            gain_mid: -6.0,
            gain_high: -6.0,
            gain_low: 6.0,
        };
        let bytes = pkt.pack();
        socket.send_to(&bytes, "127.0.0.1:9001").unwrap();
    }
}