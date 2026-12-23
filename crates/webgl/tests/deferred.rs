//! Draws that wait to be filled together give the same pixels as single ones.
use rabbithole_webgl::{gl::*, Context};

fn program(c: &mut Context) -> u32 {
    let p = c.create_program();
    for (kind, source) in [
        (VERTEX_SHADER, "attribute vec2 a;varying vec2 v;uniform vec4 u_move;void main(){v=a*.5+.5;gl_Position=vec4(a*u_move.zw+u_move.xy,0.,1.);}"),
        (FRAGMENT_SHADER, "precision mediump float;varying vec2 v;uniform vec4 u_color;uniform sampler2D u_image;void main(){gl_FragColor=u_color*texture2D(u_image,v);}"),
    ] {
        let s = c.create_shader(kind).unwrap();
        c.shader_source(s, source).unwrap();
        c.compile_shader(s).unwrap();
        c.attach_shader(p, s).unwrap();
    }
    c.link_program(p).unwrap();
    assert!(c.program_link_status(p).unwrap());
    p
}

fn scene(deferred: bool) -> (Vec<u8>, u64) {
    let mut c = Context::new(150, 133).unwrap();
    c.set_deferred(deferred);
    let p = program(&mut c);
    c.use_program(p).unwrap();
    let (place, color) = (c.get_uniform_location(p, "u_move").unwrap().unwrap(), c.get_uniform_location(p, "u_color").unwrap().unwrap());
    let b = c.create_buffer();
    c.bind_buffer(ARRAY_BUFFER, b).unwrap();
    let quad: Vec<u8> = [-1f32, -1., 1., -1., -1., 1., 1., 1.].into_iter().flat_map(f32::to_le_bytes).collect();
    c.buffer_data(ARRAY_BUFFER, &quad).unwrap();
    c.vertex_attrib_pointer(0, 2, FLOAT, false, 0, 0).unwrap();
    c.enable_vertex_attrib_array(0, true).unwrap();
    let images: Vec<u32> = (0..2)
        .map(|k| {
            let t = c.create_texture();
            c.bind_texture(TEXTURE_2D, t).unwrap();
            for (name, value) in [(TEXTURE_MIN_FILTER, LINEAR), (TEXTURE_MAG_FILTER, LINEAR), (TEXTURE_WRAP_S, CLAMP_TO_EDGE), (TEXTURE_WRAP_T, CLAMP_TO_EDGE)] {
                c.tex_parameter_i(TEXTURE_2D, name, value as i32).unwrap();
            }
            let texels: Vec<u8> = (0..16u32).map(|i| (255 - (i * (31 + 40 * k)) % 200) as u8).collect();
            c.tex_image_2d(TEXTURE_2D, 0, RGBA, 2, 2, 0, RGBA, UNSIGNED_BYTE, Some(&texels)).unwrap();
            t
        })
        .collect();
    c.clear_color([0.2, 0.3, 0.1, 1.]);
    c.clear(COLOR_BUFFER_BIT).unwrap();
    c.blend_func(SRC_ALPHA, ONE_MINUS_SRC_ALPHA).unwrap();
    for i in 0..60u32 {
        let t = i as f32;
        // Everything a draw takes along changes before the next one.
        c.enable_blend(i % 3 != 0);
        c.enable_scissor(i % 7 == 0);
        c.scissor(10 + i as i32, 5, 60, 90).unwrap();
        c.color_mask([i % 5 != 0, true, i % 4 != 0, true]);
        c.bind_texture(TEXTURE_2D, images[i as usize % 2]).unwrap();
        c.uniform_f32_components(place, 4, &[(t * 0.7).sin() * 0.8, (t * 1.3).cos() * 0.8, 0.1 + t * 0.011, 0.5 - t * 0.007]).unwrap();
        c.uniform_f32_components(color, 4, &[0.3 + t * 0.01, 1. - t * 0.012, 0.5, 0.35 + t * 0.01]).unwrap();
        c.draw_arrays(TRIANGLE_STRIP, 0, 4).unwrap();
    }
    c.flush();
    (c.framebuffer_rgba().to_vec(), c.samples_passed())
}

#[test]
fn waiting_draws_give_the_same_pixels() {
    let (single, together) = (scene(false), scene(true));
    assert!(single.1 > 10_000);
    assert_eq!(single.1, together.1);
    assert!(single.0 == together.0);
}
