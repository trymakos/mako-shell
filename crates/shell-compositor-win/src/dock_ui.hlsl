// Icon overlay for the first Dock slice. New in mako-shell; the glass itself
// comes from the legacy dock_glass.hlsl.
cbuffer Quad : register(b0) {
    float4 dest;   // x, y, width, height in canvas pixels
    float4 uv;     // u0, v0, u1, v1 in the icon atlas
    float4 canvas; // inverse canvas width and height
    float4 color;  // straight alpha tint
};
Texture2D<float4> icons : register(t0);
SamplerState icon_sampler : register(s0);

struct OverlayOut {
    float4 pos : SV_Position;
    float2 uv : TEXCOORD0;
};

OverlayOut overlay_vertex(uint id : SV_VertexID) {
    float2 corner = float2(id & 1, (id >> 1) & 1);
    float2 px = dest.xy + corner * dest.zw;
    float2 ndc = float2(px.x * canvas.x * 2.0 - 1.0, 1.0 - px.y * canvas.y * 2.0);
    OverlayOut o;
    o.pos = float4(ndc, 0.0, 1.0);
    o.uv = uv.xy + corner * (uv.zw - uv.xy);
    return o;
}

float4 overlay_pixel(OverlayOut i) : SV_Target {
    return icons.Sample(icon_sampler, i.uv) * color;
}
