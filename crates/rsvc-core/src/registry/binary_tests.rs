use super::{BYTES_PER_ROW, Width, row, rows};
use crate::registry::MOST_DATA;

#[test]
fn row_counts_match_ceil_division() {
    assert_eq!(rows(0), 0);
    assert_eq!(rows(1), 1);
    assert_eq!(rows(16), 1);
    assert_eq!(rows(17), 2);
    assert_eq!(rows(32), 2);
    assert_eq!(rows(33), 3);
    assert_eq!(rows(MOST_DATA), MOST_DATA / BYTES_PER_ROW);
}

#[test]
fn formats_all_four_widths_in_little_endian() {
    let data: Vec<u8> = (0x01..=0x10).collect();

    let one = row(&data, Width::One, 0);
    assert_eq!(one.offset, 0);
    assert_eq!(one.offset_text, "00000000");
    assert_eq!(one.hex, "01 02 03 04 05 06 07 08 09 0a 0b 0c 0d 0e 0f 10");
    assert_eq!(one.chars, "................");

    let two = row(&data, Width::Two, 0);
    assert_eq!(two.hex, "0201 0403 0605 0807 0a09 0c0b 0e0d 100f");

    let four = row(&data, Width::Four, 0);
    assert_eq!(four.hex, "04030201 08070605 0c0b0a09 100f0e0d");

    let eight = row(&data, Width::Eight, 0);
    assert_eq!(eight.hex, "0807060504030201 100f0e0d0c0b0a09");
}

#[test]
fn handles_partial_trailing_rows_and_printable_ascii() {
    // 16 bytes on row 0, then 5 bytes on row 1.
    let mut data = b"Hello, World!\x00\x7f\x80".to_vec();
    data.extend_from_slice(&[0x3c, 0x00, 0x00, 0x00, 0xab]);

    assert_eq!(rows(data.len()), 2);

    let first = row(&data, Width::One, 0);
    assert_eq!(first.offset, 0);
    assert_eq!(first.offset_text, "00000000");
    assert_eq!(first.chars, "Hello, World!...");

    // Row 1 has 5 bytes: partial trailing groups show only the bytes present.
    let second_one = row(&data, Width::One, 1);
    assert_eq!(second_one.offset, 16);
    assert_eq!(second_one.offset_text, "00000010");
    assert_eq!(second_one.hex, "3c 00 00 00 ab");
    assert_eq!(second_one.chars, "<....");

    let second_two = row(&data, Width::Two, 1);
    assert_eq!(second_two.hex, "003c 0000 ab");

    let second_four = row(&data, Width::Four, 1);
    assert_eq!(second_four.hex, "0000003c ab");

    let second_eight = row(&data, Width::Eight, 1);
    assert_eq!(second_eight.hex, "ab0000003c");
}

#[test]
fn out_of_range_and_one_megabyte_last_row() {
    let empty = row(&[], Width::One, 0);
    assert_eq!(empty.offset, 0);
    assert_eq!(empty.hex, "");
    assert_eq!(empty.chars, "");

    let past = row(&[1, 2, 3], Width::Four, 5);
    assert_eq!(past.offset, 80);
    assert_eq!(past.offset_text, "00000050");
    assert_eq!(past.hex, "");
    assert_eq!(past.chars, "");

    let overflow = row(&[1], Width::One, usize::MAX);
    assert_eq!(overflow.offset, usize::MAX);
    assert_eq!(overflow.hex, "");

    // Compute only the last row of a 1 MB buffer.
    let mut megabyte = vec![0u8; MOST_DATA];
    let last_start = MOST_DATA - BYTES_PER_ROW;
    megabyte[last_start..].copy_from_slice(b"0123456789ABCDEF");
    let last_index = rows(megabyte.len()) - 1;
    let last = row(&megabyte, Width::One, last_index);
    assert_eq!(last.offset, last_start);
    assert_eq!(last.offset_text, "000ffff0");
    assert_eq!(last.chars, "0123456789ABCDEF");
}
