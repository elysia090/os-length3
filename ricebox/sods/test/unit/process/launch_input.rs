use super::*;
#[test]
fn framing_requires_exact_lengths_and_complete_consumption() {
    assert!(Program::files(&[0; 4]).unwrap().is_empty());
    let mut data = Program::frame(&Source::whole(vec![42]), &[0; 4]);
    assert!(Program::parse(&data).unwrap().load(None).is_err());
    data.push(0);
    assert!(Program::parse(&data).is_err());
    assert!(Program::parse_owned(data.clone()).is_err());
    data.pop();
    for n in 0..data.len() {
        assert!(Program::parse(&data[..n]).is_err());
        assert!(Program::parse_owned(data[..n].to_vec()).is_err());
    }
    data[4..8].copy_from_slice(&1025u32.to_le_bytes());
    assert!(Program::parse(&data).is_err());
    assert!(Program::parse_owned(data).is_err());
}

#[test]
fn owned_frame_reuses_disjoint_payloads_and_preserves_namespace() {
    let mut encoded = b"SODSSRC1".to_vec();
    encoded.extend_from_slice(&8195u64.to_le_bytes());
    encoded.extend_from_slice(&2u32.to_le_bytes());
    for (offset, data) in [(0u64, &b"ab"[..]), (8192, &b"cde"[..])] {
        encoded.extend_from_slice(&offset.to_le_bytes());
        encoded.extend_from_slice(&(data.len() as u64).to_le_bytes());
        encoded.extend_from_slice(data);
    }
    let mut namespace = Vec::new();
    for field in [1u32, 2, 0o100644, 0, 0] {
        namespace.extend_from_slice(&field.to_le_bytes());
    }
    namespace.extend_from_slice(&3u64.to_le_bytes());
    namespace.extend_from_slice(&3u32.to_le_bytes());
    namespace.extend_from_slice(&1u32.to_le_bytes());
    namespace.extend_from_slice(b"/xyes");
    let frame = Program::frame(&Source::decode(&encoded).unwrap(), &namespace);
    let original = frame.clone();
    let first = frame.as_ptr().wrapping_add(8 + 20 + 16);
    let Program { source, files } = Program::parse_owned(frame).unwrap();
    assert_eq!(source.get(0, 2).unwrap().as_ptr(), first);
    assert_eq!(source.get(8192, 3).unwrap().as_ptr(), first.wrapping_add(2 + 16));
    assert!(source.get(2, 1).is_err());
    assert_eq!(source.encoded_len(), encoded.len());
    assert_eq!(Program::frame(&source, &namespace), original);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path.as_slice(), b"/x");
    assert_eq!(files[0].bytes.as_deref(), Some(&b"yes"[..]));

    // Neither a shortened source nor one spilling into the namespace is valid.
    for n in [encoded.len() - 1, encoded.len() + 1] {
        let mut corrupt = original.clone();
        corrupt[..4].copy_from_slice(&(n as u32).to_le_bytes());
        assert!(Program::parse(&corrupt).is_err());
        assert!(Program::parse_owned(corrupt).is_err());
    }
}
