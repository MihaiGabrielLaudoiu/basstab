#[path = "../src/export.rs"]
mod export;

#[cfg(test)]
mod integration {
    use super::export::*;
    use std::io::Read;

    fn read_vlq(data: &[u8], pos: &mut usize) -> u32 {
        let mut v = 0u32;
        loop {
            let b = data[*pos];
            *pos += 1;
            v = (v << 7) | (b & 0x7f) as u32;
            if b & 0x80 == 0 {
                return v;
            }
        }
    }

    fn parse_midi(data: &[u8]) -> (u16, u32, Vec<(u32, u32, i32)>) {
        assert_eq!(&data[0..4], b"MThd");
        let hlen = u32::from_be_bytes(data[4..8].try_into().unwrap());
        assert_eq!(hlen, 6);
        let format = u16::from_be_bytes(data[8..10].try_into().unwrap());
        let tracks = u16::from_be_bytes(data[10..12].try_into().unwrap());
        let tpq = u16::from_be_bytes(data[12..14].try_into().unwrap());
        assert_eq!((format, tracks), (0, 1));
        assert_eq!(&data[14..18], b"MTrk");
        let tlen = u32::from_be_bytes(data[18..22].try_into().unwrap()) as usize;
        assert_eq!(22 + tlen, data.len());

        let (mut p, end) = (22usize, 22 + tlen);
        let (mut tick, mut tempo) = (0u32, 0u32);
        let mut open = std::collections::HashMap::new();
        let mut notes = Vec::new();
        while p < end {
            tick += read_vlq(data, &mut p);
            let status = data[p];
            p += 1;
            if status == 0xff {
                let kind = data[p];
                let len = data[p + 1] as usize;
                let body = &data[p + 2..p + 2 + len];
                if kind == 0x51 {
                    tempo = ((body[0] as u32) << 16) | ((body[1] as u32) << 8) | body[2] as u32;
                }
                p += 2 + len;
                continue;
            }
            let kind = status & 0xf0;
            assert!(kind == 0x80 || kind == 0x90, "status {status:#x}");
            let note = data[p] as i32;
            let vel = data[p + 1];
            p += 2;
            if kind == 0x90 && vel > 0 {
                open.insert(note, tick);
            } else if let Some(on) = open.remove(&note) {
                notes.push((on, tick - on, note));
            }
        }
        (tpq, tempo, notes)
    }

    #[test]
    fn vlq_roundtrip() {
        for v in [0u32, 1, 127, 128, 8192, 0x0f_ff_ff, 0x10_00_00_00] {
            let mut raw = Vec::new();
            fn push(out: &mut Vec<u8>, mut v: u32) {
                let mut buf = [0u8; 5];
                let mut i = 5;
                loop {
                    i -= 1;
                    buf[i] = (v & 0x7f) as u8 | if i == 4 { 0 } else { 0x80 };
                    v >>= 7;
                    if v == 0 {
                        break;
                    }
                }
                out.extend_from_slice(&buf[i..]);
            }
            push(&mut raw, v);
            let mut p = 0;
            assert_eq!(read_vlq(&raw, &mut p), v, "bytes {raw:?}");
        }
    }

    #[test]
    fn midi_roundtrip_from_file() {
        let bpm = 100.0;
        let tpq = 96;
        let notes = vec![
            Note {
                start: 0.0,
                dur: 0.6,
                midi: 28,
            },
            Note {
                start: 0.6,
                dur: 0.3,
                midi: 33,
            },
            Note {
                start: 1.2,
                dur: 0.3,
                midi: 43,
            },
        ];
        let dir = std::env::temp_dir().join(format!("basstab-midi-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("roundtrip.mid");
        let written = export_midi(&path, &notes, bpm, tpq).unwrap();
        let mut data = Vec::new();
        std::fs::File::open(&path)
            .unwrap()
            .read_to_end(&mut data)
            .unwrap();
        assert_eq!(written, data.len());
        let (got_tpq, tempo, got) = parse_midi(&data);
        assert_eq!(got_tpq, tpq);
        assert_eq!(tempo, 600_000);
        assert_eq!(got.len(), 3);
        let spb = 60.0 / bpm;
        for (src, (on, len, pitch)) in notes.iter().zip(&got) {
            assert_eq!(*pitch, src.midi);
            assert!((*on as f32 * spb / tpq as f32 - src.start).abs() < 0.05);
            assert!((*len as f32 * spb / tpq as f32 - src.dur).abs() < 0.05);
        }
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }

    #[test]
    fn midi_empty_and_clamped() {
        let data = write_midi(&[], 120.0, 480);
        let (tpq, tempo, notes) = parse_midi(&data);
        assert_eq!((tpq, tempo), (480, 500_000));
        assert!(notes.is_empty());

        let data = write_midi(
            &[
                Note {
                    start: 1.0,
                    dur: 0.2,
                    midi: 200,
                },
                Note {
                    start: 0.0,
                    dur: 0.2,
                    midi: -5,
                },
            ],
            120.0,
            48,
        );
        let (_, _, got) = parse_midi(&data);
        assert_eq!(got.len(), 2);
        assert!(got[0].0 <= got[1].0);
        assert_eq!((got[0].2, got[1].2), (0, 127));
    }

    #[test]
    fn tab_shape_and_bar_numbers() {
        let frets: Vec<(usize, i32)> = (0..10i32).map(|i| (i as usize % 4, i % 5)).collect();
        let tab = ascii_tab(&frets, 8, 4);
        let lines: Vec<&str> = tab.trim_end().lines().collect();
        assert_eq!(lines.len(), 11);
        for (l, name) in lines[0..4].iter().zip(['G', 'D', 'A', 'E']) {
            assert_eq!(l.chars().next().unwrap(), name);
        }
        assert_eq!(lines[0], "G|0---|4---");
        assert_eq!(lines[4].trim(), "1");
        assert_eq!(lines[10].trim(), "3");
        assert_eq!(TAB_COLS, 72);
        assert_eq!(DEFAULT_BEATS_PER_BAR, 4);
        assert_eq!(bar_of_column(4, 4), 1);
        assert_eq!(fret_of(43, 20), Some((3, 0)));
    }
}
