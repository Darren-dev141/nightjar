#version 300 es
#extension GL_EXT_YUV_target : require
precision highp float;
precision highp int;
uniform highp __samplerExternal2DY2YEXT source;
uniform mat4 textureTransform;
uniform int maximum;
out vec4 color;
vec3 raw(vec2 pixel) {
    vec2 coordinate = pixel / 256.0;
    coordinate.y = 1.0 - coordinate.y;
    return texture(source, (textureTransform * vec4(coordinate, 0.0, 1.0)).xy).xyz * float(maximum);
}
// The clips' samples: 8x8 flat blocks, 32 luma and 16 chroma samples wide
// (fixture_y_sample and fixture_uv_sample in protocol/desktop-media/src/stream/packed444.rs).
int expectedY(ivec2 block) {
    int index = block.y * 8 + block.x;
    if (maximum > 255) {
        return block.y < 4 ? 160 + (index * 77 + block.y * 29 + 19) % 704
                           : 384 + ((index - 32) * 53 + block.y * 19 + 11) % 256;
    }
    return block.y < 4 ? 40 + (index * 19 + block.x * 7 + 5) % 176
                       : 96 + ((index - 32) * 13 + block.x * 5 + 3) % 64;
}
ivec2 expectedUV(ivec2 block) {
    int index = block.y * 8 + block.x;
    if (maximum > 255) {
        return 384 + ivec2(index * 53 + block.y * 21 + 43, index * 69 + block.y * 37 + 115) % 256;
    }
    return 96 + ivec2(index * 13 + block.x * 5 + 11, index * 17 + block.y * 9 + 29) % 64;
}
void main() {
    ivec2 p = ivec2(gl_FragCoord.xy);
    ivec2 block = p / 32;
    float actualY = raw(vec2(p) + 0.5).x;
    vec2 actualUV = raw(vec2((p / 2) * 2 + 1)).yz;
    bool exact = abs(actualY - float(expectedY(block))) < 0.6 &&
                 all(lessThan(abs(actualUV - vec2(expectedUV(block))), vec2(0.6)));
    color = exact ? vec4(1.0) : vec4(0.0, 0.0, 0.0, 1.0);
}
