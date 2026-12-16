use super::*;
#[test]
fn framing_requires_exact_lengths_and_complete_consumption() {
    assert!(Program::files(&[0; 4]).unwrap().is_empty());
    let mut data = Program::frame(&Source::whole(vec![42]), &[0; 4]);
    assert!(Program::parse(&data).unwrap().load(None).is_err());
    data.push(0);
    assert!(Program::parse(&data).is_err());
    data.pop();
    for n in 0..data.len() {
        assert!(Program::parse(&data[..n]).is_err());
    }
    data[4..8].copy_from_slice(&1025u32.to_le_bytes());
    assert!(Program::parse(&data).is_err());
}
