struct Scene {
    view_projection: mat4x4<f32>,
    model: mat4x4<f32>,
}

@group(0) @binding(0) var<uniform> scene: Scene;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) normal: vec3<f32>,
}

@vertex
fn vs_main(@location(0) position: vec3<f32>, @location(1) normal: vec3<f32>) -> VertexOutput {
    var output: VertexOutput;
    output.position = scene.view_projection * scene.model * vec4<f32>(position, 1.0);
    output.normal = (scene.model * vec4<f32>(normal, 0.0)).xyz;
    return output;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let light = normalize(vec3<f32>(0.4, 0.8, 0.5));
    let lit = 0.22 + 0.78 * max(dot(normalize(input.normal), light), 0.0);
    return vec4<f32>(vec3<f32>(0.08, 0.63, 0.81) * lit, 1.0);
}
