use rabbithole_webgl::{gl::*, Context, Error};

const MIB: usize = 1024 * 1024;

/// A scene made of many meshes keeps more vertex data alive than one buffer's
/// limit allows. Each buffer stays bounded, but their sum must not be capped at
/// the single-buffer size: such a cap made every later upload fail and the
/// meshes drawn from those buffers disappeared.
#[test]
fn many_buffers_may_hold_more_than_one_buffer_limit_in_total() {
    let mut c = Context::new_webgl2(4, 4).unwrap();
    let mut ids = Vec::new();
    for _ in 0..5 {
        let b = c.create_buffer();
        c.bind_buffer(ARRAY_BUFFER, b).unwrap();
        c.buffer_data_size(ARRAY_BUFFER, 30 * MIB).unwrap();
        ids.push(b);
    }
    // One buffer above the single-buffer limit is still refused.
    let b = c.create_buffer();
    c.bind_buffer(ARRAY_BUFFER, b).unwrap();
    assert_eq!(c.buffer_data_size(ARRAY_BUFFER, 64 * MIB + 1), Err(Error::OutOfMemory));
    // Freed storage is returned to the budget.
    for id in ids {
        c.delete_buffer(id).unwrap();
    }
    c.buffer_data_size(ARRAY_BUFFER, 60 * MIB).unwrap();
}
