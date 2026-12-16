use super::*;
#[test]
fn original_signed_range_precedes_output_validation_and_offer_clamping() {
    let mut fs = FileSystem::from_entries(vec![InputEntry {
        path: b"/data".to_vec(),
        mode: 0o100644,
        uid: 65534,
        gid: 65534,
        size: 6,
        bytes: Some(b"abcdef".to_vec()),
        complete: false,
    }])
    .unwrap();
    let input = fs.open(b"/data", 0).unwrap() as u64;
    let max = i64::MAX as u64;
    for (position, count, output, expected) in [
        (0, max, 1, Ok(6)),
        (1, max - 1, 1, Ok(5)),
        (1, max, 1, Err(-22)),
        (0, 1 << 63, 1, Err(-22)),
        (0, u64::MAX, 1, Err(-22)),
        (0, 1 << 63, 63, Err(-22)),
        (1, max, 63, Err(-22)),
        (0, 1, 63, Err(-9)),
        (6, 0, 63, Err(-9)),
        (6, max - 6, 1, Ok(0)),
        (6, max - 5, 1, Err(-22)),
        (0, max, input, Err(-9)),
        (0, 1 << 63, input, Err(-22)),
    ] {
        assert_eq!(fs.seek(input, position, 0), Ok(position));
        let mut offers = 0;
        let actual = fs.send_file(output, input, count, |stream, bytes| {
            offers += 1;
            assert_eq!(stream, 1);
            assert_eq!(bytes, &b"abcdef"[position as usize..]);
            bytes.len() as i64
        });
        assert_eq!(actual, expected, "position={position} count={count}");
        let committed = expected.unwrap_or(0);
        assert_eq!(offers, usize::from(committed > 0));
        assert_eq!(fs.seek(input, 0, 1), Ok(position + committed));
    }
    for input in [1, 63] {
        assert_eq!(
            fs.send_file(63, input, u64::MAX, |_, _| panic!("invalid input")),
            Err(-9)
        );
    }
}
#[test]
fn accepted_prefix_alone_advances_shared_input_position() {
    let entry = InputEntry {
        path: b"/data".to_vec(),
        mode: 0o100644,
        uid: 65534,
        gid: 65534,
        size: 6,
        bytes: Some(b"abcdef".to_vec()),
        complete: false,
    };
    let mut fs = FileSystem::from_entries(vec![entry.clone()]).unwrap();
    let input = fs.open(b"/data", 0x80000).unwrap() as u64;
    let alias = fs.duplicate(input, 7, false).unwrap() as u64;
    assert_eq!(fs.duplicate_to(1, 9, false), Ok(9));
    assert_eq!(
        fs.send_file(9, input, 4, |stream, bytes| {
            assert_eq!(stream, 1);
            assert_eq!(bytes, b"abcd");
            2
        }),
        Ok(2)
    );
    assert_eq!(fs.seek(alias, 0, 1), Ok(2));
    for result in [i32::MIN as i64, -4096, -11, 0] {
        assert_eq!(
            fs.send_file(1, alias, 1 << 24, |_, bytes| {
                assert_eq!(bytes, b"cdef");
                result
            }),
            Ok(result)
        );
        assert_eq!(fs.seek(input, 0, 1), Ok(2));
    }
    assert_eq!(
        fs.send_file(2, alias, 3, |stream, bytes| {
            assert_eq!(stream, 2);
            assert_eq!(bytes, b"cde");
            3
        }),
        Ok(3)
    );
    assert_eq!(
        fs.send_file(1, input, 1 << 24, |_, bytes| {
            assert_eq!(bytes, b"f");
            1
        }),
        Ok(1)
    );
    assert_eq!(
        fs.send_file(1, input, 1, |_, _| panic!("EOF must not offer output")),
        Ok(0)
    );
    assert_eq!(fs.seek(input, 0, 0), Ok(0));
    assert_eq!(
        fs.send_file(1, input, 0, |_, _| panic!(
            "zero count must not offer output"
        )),
        Ok(0)
    );
    assert_eq!(fs.seek(alias, 0, 1), Ok(0));
    assert_eq!(fs.descriptor_flags(input), Ok(1));
    assert_eq!(fs.descriptor_flags(alias), Ok(0));
    assert_eq!(
        fs.send_file(input, alias, 1, |_, _| panic!("readonly output")),
        Err(-9)
    );
    assert_eq!(fs.close(input), 0);
    assert_eq!(
        fs.send_file(1, input, 1, |_, _| panic!("closed input")),
        Err(-9)
    );
    let mut independent = FileSystem::from_entries(vec![entry]).unwrap();
    let fresh = independent.open(b"/data", 0).unwrap() as u64;
    assert_eq!(
        independent.send_file(1, fresh, 2, |_, bytes| {
            assert_eq!(bytes, b"ab");
            2
        }),
        Ok(2)
    );
    assert_eq!(fs.seek(alias, 0, 1), Ok(0));
}
