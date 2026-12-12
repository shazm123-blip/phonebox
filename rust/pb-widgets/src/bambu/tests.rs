use super::*;

#[test]
fn merges_bambu_reports_h2_packed_temps_and_splits_jpegs() {
    assert_eq!(
        clean_serial(Some(" 01p00a1234 ")).as_deref(),
        Some("01P00A1234")
    );
    assert!(clean_serial(Some("01P/BAD#")).is_none());
    assert_eq!(
        clean_fingerprint(Some("AA:BB-cc 00".repeat(8).as_str())).map(|s| s.len()),
        Some(64)
    );

    // X1C serial ("00M...") reads chamber_temper; A1 ("039...") ignores it
    let mut rep_x1 = BambuReport::default();
    let msg = json!({
        "print": {
            "gcode_state": "running",
            "subtask_name": "Gearbox.3mf",
            "mc_percent": "42",
            "mc_remaining_time": 100,
            "layer_num": 10,
            "total_layer_num": 200,
            "print_error": 0,
            "nozzle_temper": "219.94",
            "nozzle_target_temper": 220,
            "bed_temper": 59.5,
            "bed_target_temper": 60,
            "chamber_temper": 31.2
        }
    });
    assert!(rep_x1.merge(&msg, "00M00A0001", 100_000));
    let job = rep_x1.to_job().unwrap();
    assert_eq!(job.status.as_deref(), Some("RUNNING"));
    assert_eq!(job.percent, Some(42));
    assert_eq!(job.remaining_min, Some(100.0));
    assert_eq!(job.chamber, Some(31.2));
    assert_eq!(job.error_code, None);

    // Leaving RUNNING deducts elapsed time cleanly
    assert!(rep_x1.merge(
        &json!({"print": {"gcode_state": "PAUSE"}}),
        "00M00A0001",
        190_000
    ));
    let job2 = rep_x1.to_job().unwrap();
    assert_eq!(job2.status.as_deref(), Some("PAUSE"));
    assert_eq!(job2.remaining_min, Some(98.5));

    // H2 packed temps: cur = 215, tgt = 220 -> (220 << 16) | 215
    let mut rep_h2 = BambuReport::default();
    let packed_noz = (220i64 << 16) | 215;
    let packed_bed = (65i64 << 16) | 64;
    assert!(rep_h2.merge(
        &json!({
            "print": {
                "chamber_temper": 5,
                "device": {
                    "extruder": { "state": 16, "info": [{"id": 0, "temp": 0}, {"id": 1, "temp": packed_noz}] },
                    "bed": { "info": { "temp": packed_bed } },
                    "ctc": { "info": { "temp": 40 } }
                }
            }
        }),
        "094800001",
        200_000
    ));
    let jh2 = rep_h2.to_job().unwrap();
    assert_eq!(jh2.nozzle, Some(215.0));
    assert_eq!(jh2.nozzle_target, Some(220.0));
    assert_eq!(jh2.bed, Some(64.0));
    assert_eq!(jh2.bed_target, Some(65.0));
    assert_eq!(jh2.chamber, Some(40.0));

    // JPEG splitter + 80-byte login packet
    let login = build_bambu_jpeg_login_packet("12345678");
    assert_eq!(u32::from_le_bytes(login[0..4].try_into().unwrap()), 0x40);
    assert_eq!(u32::from_le_bytes(login[4..8].try_into().unwrap()), 0x3000);
    assert_eq!(&login[16..20], b"bblp");
    assert_eq!(&login[48..56], b"12345678");

    let mut sp = JpegSplitter::new(1024);
    let mut frames = Vec::new();
    sp.push(
        &[0x00, 0xFF, 0xD8, 0x11, 0x22, 0xFF, 0xD9, 0xFF, 0xD8, 0x33],
        |f| frames.push(f),
    );
    sp.push(&[0xFF, 0xD9], |f| frames.push(f));
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0], vec![0xFF, 0xD8, 0x11, 0x22, 0xFF, 0xD9]);
    assert_eq!(frames[1], vec![0xFF, 0xD8, 0x33, 0xFF, 0xD9]);
}

#[test]
fn jpeg_splitter_handles_split_markers_across_small_chunks_in_linear_time() {
    let mut sp = JpegSplitter::new(64);
    let mut frames = Vec::new();
    // Split SOI across chunks (0xFF | 0xD8) and split EOI across chunks (0xFF | 0xD9)
    for chunk in [
        &[0x12u8, 0xFF][..],
        &[0xD8, 0x01, 0x02, 0xFF][..],
        &[0x00, 0x03, 0xFF][..],
        &[0xD9, 0x99, 0xFF][..],
        &[0xD8, 0xAA, 0xFF, 0xD9][..],
    ] {
        sp.push(chunk, |f| frames.push(f));
    }
    assert_eq!(frames.len(), 2);
    assert_eq!(
        frames[0],
        vec![0xFF, 0xD8, 0x01, 0x02, 0xFF, 0x00, 0x03, 0xFF, 0xD9]
    );
    assert_eq!(frames[1], vec![0xFF, 0xD8, 0xAA, 0xFF, 0xD9]);

    // Oversized frame without EOI resets cleanly and recovers next valid frame
    sp.push(&[0xFF, 0xD8], |f| frames.push(f));
    sp.push(&[0x11; 80], |f| frames.push(f));
    sp.push(&[0xFF, 0xD8, 0x42, 0xFF, 0xD9], |f| frames.push(f));
    assert_eq!(frames.len(), 3);
    assert_eq!(frames[2], vec![0xFF, 0xD8, 0x42, 0xFF, 0xD9]);
}
