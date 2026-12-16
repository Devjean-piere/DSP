
use anyhow::{anyhow, Result};
use pipewire as pw;

use pipewire::sys;
use libspa_sys;

use BandEqLib::{BandEq, BandEqGains};
use BandEqProtocol::GainPackage;

use std::ffi::{c_void, CStr};
use std::net::UdpSocket;
use std::ptr;
use std::sync::{Arc, Mutex};
use std::thread::spawn;

// ============================================================
// DSP STATE
// ============================================================

#[repr(C)]
struct PortData {
    _unused: u8,
}

struct DspState {
    gains: Arc<Mutex<BandEqGains>>,
    current_gains: BandEqGains,

    left_eq: BandEq,
    right_eq: BandEq,

    input_left: *mut c_void,
    input_right: *mut c_void,

    output_left: *mut c_void,
    output_right: *mut c_void,
}

// ============================================================
// UDP SERVER
// ============================================================

fn start_udp_server(server_gains: Arc<Mutex<BandEqGains>>) {
    spawn(move || {
        let socket = UdpSocket::bind("127.0.0.1:9001").unwrap();
        let mut buf = [0u8; 64];

        loop {
            let (len, src) = match socket.recv_from(&mut buf) {
                Ok(result) => result,
                Err(err) => {
                    eprintln!("UDP receive error: {err}");
                    continue;
                }
            };

            match GainPackage::unpack(&buf[..len]) {
                None => {}

                Some(GainPackage::Get { magic_byte, r_id }) => {
                    if magic_byte == 9 {
                        let gains = server_gains.lock().unwrap();

                        let packet = GainPackage::GetReturn {
                            magic_byte,
                            r_id,
                            gain_high: gains.high,
                            gain_low: gains.low,
                            gain_mid: gains.mid,
                        };

                        let bytes = packet.pack();

                        if let Err(err) = socket.send_to(&bytes, src) {
                            eprintln!("UDP send error: {err}");
                        }
                    }
                }

                Some(GainPackage::Set {
                         magic_byte,
                         gain_low,
                         gain_mid,
                         gain_high,
                     }) => {
                    if magic_byte == 9 {
                        let mut gains = server_gains.lock().unwrap();

                        *gains = BandEqGains {
                            low: gain_low,
                            mid: gain_mid,
                            high: gain_high,
                        };
                    }
                }

                Some(GainPackage::GetReturn { .. }) => {}
            }
        }
    });
}

// ============================================================
// PORT CREATION
// ============================================================

unsafe fn add_audio_port(
    filter: *mut sys::pw_filter,
    direction: libspa_sys::spa_direction,
    name: &'static CStr,
    channel: &'static CStr,
) -> Result<*mut c_void> {
    let properties = unsafe {
        sys::pw_properties_new(
            c"format.dsp".as_ptr(),
            c"32 bit float mono audio".as_ptr(),

            c"port.name".as_ptr(),
            name.as_ptr(),

            c"audio.channel".as_ptr(),
            channel.as_ptr(),

            ptr::null::<std::ffi::c_char>(),
        )
    };

    if properties.is_null() {
        return Err(anyhow!("Failed to create port properties"));
    }

    let port = unsafe {
        sys::pw_filter_add_port(
            filter,
            direction,
            sys::pw_filter_port_flags_PW_FILTER_PORT_FLAG_MAP_BUFFERS,
            std::mem::size_of::<PortData>(),
            properties,
            ptr::null_mut(),
            0,
        )
    };

    if port.is_null() {
        return Err(anyhow!(
            "Failed to create PipeWire port: {:?}",
            name
        ));
    }

    Ok(port)
}

// ============================================================
// AUDIO PROCESS CALLBACK
// ============================================================

unsafe fn process_channel(
    input_port: *mut c_void,
    output_port: *mut c_void,
    frames: u32,
    eq: &mut BandEq,
) {
    let input = unsafe {
        sys::pw_filter_get_dsp_buffer(input_port, frames) as *const f32
    };

    let output = unsafe {
        sys::pw_filter_get_dsp_buffer(output_port, frames) as *mut f32
    };

    match (input.is_null(), output.is_null()) {
        // Beide Ports verbunden: normaler DSP-Betrieb
        (false, false) => {
            let input = unsafe {
                std::slice::from_raw_parts(input, frames as usize)
            };

            let output = unsafe {
                std::slice::from_raw_parts_mut(output, frames as usize)
            };

            for (input, output) in input.iter().zip(output.iter_mut()) {
                let mut sample = *input;
                eq.process(&mut sample);
                *output = sample;
            }
        }

        // Eingang fehlt: Ausgang mit Stille füllen
        (true, false) => {
            let output = unsafe {
                std::slice::from_raw_parts_mut(output, frames as usize)
            };

            output.fill(0.0);
        }

        // Ausgang fehlt: EQ-Zustand trotzdem weiterführen
        (false, true) => {
            let input = unsafe {
                std::slice::from_raw_parts(input, frames as usize)
            };

            for sample in input {
                let mut sample = *sample;
                eq.process(&mut sample);
            }
        }

        // Beide Ports fehlen: nichts zu tun
        (true, true) => {}
    }
}

unsafe extern "C" fn process_callback(
    userdata: *mut c_void,
    position: *mut libspa_sys::spa_io_position,
) {
    if userdata.is_null() || position.is_null() {
        return;
    }

    let state = unsafe {
        &mut *(userdata as *mut DspState)
    };

    let frames_u64 = unsafe {
        (*position).clock.duration
    };

    let Ok(frames) = u32::try_from(frames_u64) else {
        return;
    };

    if frames == 0 {
        return;
    }

    // Gains aktualisieren
    if let Ok(guard) = state.gains.try_lock() {
        let next_gains = *guard;
        drop(guard);

        if next_gains != state.current_gains {
            state.current_gains = next_gains;

            state.left_eq.set_gains(next_gains);
            state.right_eq.set_gains(next_gains);
        }
    }

    // Linken Kanal unabhängig verarbeiten
    unsafe {
        process_channel(
            state.input_left,
            state.output_left,
            frames,
            &mut state.left_eq,
        );
    }

    // Rechten Kanal unabhängig verarbeiten
    unsafe {
        process_channel(
            state.input_right,
            state.output_right,
            frames,
            &mut state.right_eq,
        );
    }
}

// ============================================================
// MAIN
// ============================================================

fn main() -> Result<()> {
    pw::init();

    const SAMPLE_RATE: u32 = 48_000;

    // --------------------------------------------------------
    // INITIAL GAINS
    // --------------------------------------------------------

    let initial_gains = BandEqGains {
        low: 6.0,
        mid: -6.0,
        high: -6.0,
    };

    let shared_gains = Arc::new(Mutex::new(initial_gains));

    start_udp_server(Arc::clone(&shared_gains));

    // --------------------------------------------------------
    // MAIN LOOP
    // --------------------------------------------------------

    let mainloop = unsafe {
        sys::pw_main_loop_new(ptr::null_mut())
    };

    if mainloop.is_null() {
        return Err(anyhow!("Failed to create PipeWire mainloop"));
    }

    let loop_ptr = unsafe {
        sys::pw_main_loop_get_loop(mainloop)
    };

    // --------------------------------------------------------
    // DSP STATE
    // --------------------------------------------------------

    let mut state = Box::new(DspState {
        gains: shared_gains,
        current_gains: initial_gains,

        left_eq: BandEq::new(SAMPLE_RATE as f32),
        right_eq: BandEq::new(SAMPLE_RATE as f32),

        input_left: ptr::null_mut(),
        input_right: ptr::null_mut(),

        output_left: ptr::null_mut(),
        output_right: ptr::null_mut(),
    });

    let state_ptr = (&mut *state) as *mut DspState as *mut c_void;

    // --------------------------------------------------------
    // FILTER EVENTS
    // --------------------------------------------------------

    let mut events: Box<sys::pw_filter_events> = Box::new(
        unsafe {
            std::mem::zeroed()
        }
    );

    events.version = sys::PW_VERSION_FILTER_EVENTS;
    events.process = Some(process_callback);

    // --------------------------------------------------------
    // FILTER PROPERTIES
    // --------------------------------------------------------

    let properties = unsafe {
        sys::pw_properties_new(
            c"media.type".as_ptr(),
            c"Audio".as_ptr(),

            c"media.category".as_ptr(),
            c"Filter".as_ptr(),

            c"media.role".as_ptr(),
            c"DSP".as_ptr(),

            c"node.name".as_ptr(),
            c"band-eq-dsp".as_ptr(),

            c"node.description".as_ptr(),
            c"Band EQ DSP".as_ptr(),

            c"node.force-rate".as_ptr(),
            c"48000".as_ptr(),

            ptr::null::<std::ffi::c_char>(),
        )
    };

    if properties.is_null() {
        return Err(anyhow!("Failed to create filter properties"));
    }

    // --------------------------------------------------------
    // CREATE FILTER
    // --------------------------------------------------------

    let filter = unsafe {
        sys::pw_filter_new_simple(
            loop_ptr,
            c"band-eq-dsp".as_ptr(),
            properties,
            &*events,
            state_ptr,
        )
    };

    if filter.is_null() {
        unsafe {
            sys::pw_main_loop_destroy(mainloop);
        }

        return Err(anyhow!("Failed to create PipeWire filter"));
    }

    // --------------------------------------------------------
    // INPUT PORTS
    // --------------------------------------------------------

    state.input_left = unsafe {
        add_audio_port(
            filter,
            libspa_sys::SPA_DIRECTION_INPUT,
            c"input_FL",
            c"FL",
        )?
    };

    state.input_right = unsafe {
        add_audio_port(
            filter,
            libspa_sys::SPA_DIRECTION_INPUT,
            c"input_FR",
            c"FR",
        )?
    };

    // --------------------------------------------------------
    // OUTPUT PORTS
    // --------------------------------------------------------

    state.output_left = unsafe {
        add_audio_port(
            filter,
            libspa_sys::SPA_DIRECTION_OUTPUT,
            c"output_FL",
            c"FL",
        )?
    };

    state.output_right = unsafe {
        add_audio_port(
            filter,
            libspa_sys::SPA_DIRECTION_OUTPUT,
            c"output_FR",
            c"FR",
        )?
    };

    // --------------------------------------------------------
    // CONNECT FILTER
    // --------------------------------------------------------

    let result = unsafe {
        sys::pw_filter_connect(
            filter,
            sys::pw_filter_flags_PW_FILTER_FLAG_RT_PROCESS,
            ptr::null_mut(),
            0,
        )
    };

    if result < 0 {
        unsafe {
            sys::pw_filter_destroy(filter);
            sys::pw_main_loop_destroy(mainloop);
        }

        return Err(anyhow!(
            "Failed to connect PipeWire filter: {}",
            result
        ));
    }

    // --------------------------------------------------------
    // START
    // --------------------------------------------------------

    println!("=================================");
    println!("       BAND EQ DSP");
    println!("=================================");
    println!("Sample Rate: 48000 Hz");
    println!("Format:      F32LE");
    println!("Channels:    Stereo");
    println!();
    println!("INPUT:");
    println!("  input_FL");
    println!("  input_FR");
    println!();
    println!("OUTPUT:");
    println!("  output_FL");
    println!("  output_FR");
    println!();
    println!("UDP: 127.0.0.1:9001");
    println!("=================================");

    unsafe {
        sys::pw_main_loop_run(mainloop);
    }

    // --------------------------------------------------------
    // CLEANUP
    // --------------------------------------------------------

    unsafe {
        sys::pw_filter_destroy(filter);
        sys::pw_main_loop_destroy(mainloop);
        pw::deinit();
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