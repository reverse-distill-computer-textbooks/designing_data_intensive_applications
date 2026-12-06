use std::collections::BTreeMap;
fn decode(mut data: &[u8]) -> Result<BTreeMap<u8, &[u8]>, &'static str> {
    let mut fields = BTreeMap::new();
    while !data.is_empty() {
        if data.len() < 2 || data.len() < 2 + usize::from(data[1]) {
            return Err("truncated field");
        }
        let (tag, end) = (data[0], 2 + usize::from(data[1]));
        if tag == 1 {
            fields.insert(tag, &data[2..end]);
        }
        data = &data[end..];
    }
    Ok(fields)
}
fn main() {
    assert_eq!(decode(&[2, 1, 99, 1, 2, 65, 66]).unwrap().get(&1), Some(&b"AB".as_slice()));
    assert!(decode(&[1, 5, 65]).is_err());
    println!("Old reader decoded field 1 after skipping new field 2.");
}
