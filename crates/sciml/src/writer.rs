use super::{Array, FORMAT, MAX_DEPTH, MAX_OBJECTS, MAX_VALUES, size};
use hdf5_pure::FileBuilder;
use std::collections::BTreeMap;

/// Encode a complete numeric HDF5 image using the root-relative paths from
/// [`super::read_arrays`]. The default layout flag denotes PyTorch order.
/// No file is modified. Only replace the destination after this succeeds.
pub fn write_arrays(arrays: &BTreeMap<String, Array>) -> Result<Vec<u8>, String> {
    let default_flag = Array {
        shape: vec![],
        data: vec![1.],
    };
    let flag = arrays.get(FORMAT).unwrap_or(&default_flag);
    if !flag.shape.is_empty() || !matches!(flag.data.as_slice(), [0.] | [1.]) {
        return Err(format!("{FORMAT} must be a scalar 0 or 1"));
    }
    let mut file = FileBuilder::new();
    let mut groups = BTreeMap::new();
    let mut remaining = MAX_VALUES;
    let mut objects = 0;
    for (path, array) in arrays
        .iter()
        .map(|(k, v)| (k.as_str(), v))
        .chain((!arrays.contains_key(FORMAT)).then_some((FORMAT, flag)))
    {
        if path.matches('/').count() > MAX_DEPTH
            || path
                .split('/')
                .any(|s| matches!(s, "" | "." | "..") || s.contains('\0'))
        {
            return Err(format!("invalid HDF5 path {path:?}"));
        }
        if array.shape.len() > 32 || size(&array.shape)? != array.data.len() {
            return Err(format!("{path}: invalid shape {:?}", array.shape));
        }
        remaining = remaining
            .checked_sub(array.data.len())
            .ok_or("HDF5 array limit exceeded")?;
        for (i, _) in path.match_indices('/') {
            let prefix = &path[..i];
            if arrays.contains_key(prefix) || prefix == FORMAT {
                return Err(format!("{prefix} cannot be both a dataset and a group"));
            }
            groups
                .entry(prefix)
                .or_insert_with(|| file.create_group(leaf(prefix)));
        }
        objects += 1;
        if groups.len() + objects > MAX_OBJECTS {
            return Err("HDF5 object limit exceeded".into());
        }
        let dataset = match path.rsplit_once('/') {
            Some((parent, name)) => groups
                .get_mut(parent)
                .ok_or("missing group")?
                .create_dataset(name),
            None => file.create_dataset(path),
        };
        if path == FORMAT {
            dataset.with_u8_data(&[flag.data[0] as u8]);
        } else {
            dataset.with_f64_data(&array.data);
        }
        let shape: Vec<_> = array.shape.iter().map(|&n| n as u64).collect();
        dataset.with_shape(&shape);
    }
    // A group sorts before its descendants, so finish the deepest groups first.
    while let Some((path, group)) = groups.pop_last() {
        match path.rsplit_once('/') {
            Some((parent, _)) => groups
                .get_mut(parent)
                .ok_or("missing parent group")?
                .add_group(group.finish()),
            None => file.add_group(group.finish()),
        }
    }
    file.finish().map_err(|e| format!("writing HDF5: {e}"))
}

fn leaf(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}
