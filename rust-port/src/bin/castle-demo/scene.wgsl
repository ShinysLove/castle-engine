struct Scene {
    view_projection: mat4x4<f32>,
    rotation: vec2<f32>,
}

@group(0) @binding(0) var<uniform> scene: Scene;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) light: f32,
}

fn rotate_y(v: vec3<f32>, sine: f32, cosine: f32) -> vec3<f32> {
    return vec3<f32>(cosine * v.x + sine * v.z, v.y, cosine * v.z - sine * v.x);
}

@vertex
fn vs_main(
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) instance: vec4<f32>,
) -> VertexOutput {
    let world = rotate_y(position, scene.rotation.x, scene.rotation.y) * instance.w + instance.xyz;
    let world_normal = rotate_y(normal, scene.rotation.x, scene.rotation.y);
    let light_dir = normalize(vec3<f32>(0.4, 0.8, 0.5));
    var output: VertexOutput;
    output.position = scene.view_projection * vec4<f32>(world, 1.0);
    output.light = 0.22 + 0.78 * max(dot(world_normal, light_dir), 0.0);
    return output;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(vec3<f32>(0.08, 0.63, 0.81) * input.light, 1.0);
}
