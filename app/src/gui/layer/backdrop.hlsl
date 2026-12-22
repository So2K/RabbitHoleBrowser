// The moving background of the start page. Everything is a distance function
// evaluated per pixel: no textures, no meshes, sharp at any scale.
// Compiled ahead of time into backdrop.vs.cso and backdrop.ps.cso (build.ps1).

cbuffer Frame : register(b0)
{
    float2 Size;      // of the layer, px
    float Dpi;        // device px per logical px
    float Time;       // seconds of motion
    float2 Pointer;   // px; far away when the pointer is elsewhere
    float Light;      // how strongly the pointer lights things up, 0..1
    float Fade;       // of the whole layer, 0..1
    float3 Ground;    // the page's background colour
    uint Kind;        // 0 orbit, 1 flower, 2 dots
    float3 Ink;       // lines
    float Strength;
    float3 Spark;     // second colour
    float Pad;
};

// Where the page shows its bare background (1) and where text, fields or
// menus cover it (0).
Texture2D<float> Bare : register(t0);

float4 VS(uint i : SV_VertexID) : SV_Position
{
    return float4((i & 1) * 4.0 - 1.0, 1.0 - (i >> 1) * 4.0, 0, 1);
}

static const float Tau = 6.28318531;

float2 Turn(float2 p, float a)
{
    float s, c;
    sincos(a, s, c);
    return float2(c * p.x + s * p.y, c * p.y - s * p.x);
}

float Hash(float2 p)
{
    float3 q = frac(p.xyx * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return frac((q.x + q.y) * q.z);
}

// Coverage of a hairline: distance to it and its width, both in px.
float Hair(float d, float w)
{
    return saturate(0.5 + w * 0.5 - abs(d));
}

// A star with four hollow sides, tips at r.
float Star(float2 p, float r)
{
    float2 q = sqrt(abs(p));
    float s = q.x + q.y;
    return s * s - r;
}

float Ellipse(float2 p, float2 r)
{
    float a = length(p / r);
    return a * (a - 1.0) / max(length(p / (r * r)), 1e-5);
}

// Specks drifting upwards, at most one in a cell.
float Dust(float2 p, float t)
{
    p.y += t * 1.6;
    float2 cell = floor(p / 64.0);
    float a = Hash(cell);
    float2 at = 8.0 + 48.0 * float2(Hash(cell + 17.3), Hash(cell + 41.7));
    float r = 0.45 + 0.8 * Hash(cell + 7.9);
    float d = length(p - cell * 64.0 - at) - r;
    return step(0.35, a) * saturate(0.5 - d * Dpi) * (0.32 + 0.2 * sin(t * 0.9 + a * 40.0));
}

float Orbit(float2 px, float2 p, float unit, float w)
{
    float r = length(p), sum = 0.0;
    // Twelve turning circles through the centre, and two around them.
    float2 q = Turn(p, Time * 0.0419);
    [unroll] for (int i = 0; i < 12; i++)
    {
        float2 c;
        sincos(i * Tau / 12.0, c.x, c.y);
        sum += Hair((length(q - c * 114.0) - 114.0) * unit, w) * 0.11;
    }
    sum += (Hair((r - 230.0) * unit, w) + Hair((r - 237.0) * unit, w)) * 0.15;
    // The dial turns the other way.
    q = Turn(p, -Time * 0.0236);
    sum += (Hair((r - 274.0) * unit, w) + Hair((r - 300.0) * unit, w)) * 0.19;
    [unroll] for (int k = 0; k < 3; k++)
        sum += Hair(Ellipse(Turn(q, k * Tau / 3.0), float2(158.0, 375.0)) * unit, w) * 0.13;
    float a = atan2(q.y, q.x);
    float n = round(a / Tau * 180.0);
    float m = abs(n);
    float major = fmod(m, 15.0) < 0.5 ? 1.0 : 0.0, five = fmod(m, 5.0) < 0.5 ? 1.0 : 0.0;
    float end = major > 0.0 ? 323.0 : five > 0.0 ? 314.0 : 310.0;
    float along = saturate((r - 305.0) * unit + 0.5) * saturate((end - r) * unit + 0.5);
    sum += Hair(r * sin(a - n * Tau / 180.0) * unit, w) * along * (five > 0.0 ? 0.26 : 0.13);
    // Sparks on the inner ring, every third one large.
    n = round(a / Tau * 12.0);
    float2 s = Turn(q, n * Tau / 12.0) - float2(274.0, 0.0);
    float big = fmod(abs(n), 3.0) < 0.5 ? 10.0 : 4.8;
    float lit = 0.5 + 0.14 * sin(Time * 0.8 + n * 1.7);
    sum = lerp(sum, lit, saturate(0.5 - Star(s, big) * unit * 0.6));
    return sum;
}

float Polygon(float2 p, float n, float r)
{
    float s = Tau / n, a = atan2(p.y, p.x);
    a -= s * (floor(a / s) + 0.5);
    return length(p) * cos(a) - r;
}

// The flower of life: circles of one radius on a triangular lattice.
float Flower(float2 p, float unit, float w)
{
    const float r = 78.0;
    float2 q = Turn(p, Time * 0.012);
    float2 a = float2(r, 0), b = float2(r * 0.5, r * 0.8660254);
    float2 f = floor(float2(q.x - q.y * 0.57735027, q.y * 1.15470054) / r + 0.5);
    float web = 0.0;
    [unroll] for (int i = -2; i <= 2; i++)
        [unroll] for (int j = -2; j <= 2; j++)
            if (abs(i + j) <= 2)
                web = max(web, Hair((length(q - a * (f.x + i) - b * (f.y + j)) - r) * unit, w));
    float len = length(p);
    // A slow sweep of light around the centre.
    float sweep = 0.5 + 0.5 * cos(atan2(q.y, q.x) - Time * 0.16);
    float sum = web * saturate((292.0 - len) * 0.12) * (0.09 + 0.24 * sweep * sweep * sweep);
    sum += (Hair((len - 296.0) * unit, w) + Hair((len - 312.0) * unit, w) * 0.6) * 0.17;
    q = Turn(p, -Time * 0.016);
    sum += (Hair(Polygon(q, 6.0, 372.0) * unit, w) + Hair(Polygon(Turn(q, Tau / 12.0), 6.0, 372.0) * unit, w)) * 0.1;
    sum += Hair(Polygon(Turn(p, Time * 0.008), 12.0, 500.0) * unit, w) * 0.07;
    return sum;
}

float4 PS(float4 at : SV_Position) : SV_Target
{
    float bare = Bare.Load(int3(at.xy, 0)) * Fade;
    if (bare <= 0.0)
        return 0;
    float2 dip = at.xy / Dpi;
    float unit = min(Size.x, Size.y) / 810.0;
    float2 p = (at.xy - Size * 0.5) / unit;
    float w = 0.95 * Dpi;
    float near = length(at.xy - Pointer) / Dpi;
    float torch = Light * exp(-near * near / 26000.0);
    float3 colour = Ground;
    if (Kind == 2)
    {
        float2 cell = floor(dip / 22.0);
        float2 c = (cell + 0.5) * 22.0;
        float swell = 0.5 + 0.5 * sin(c.x * 0.011 + c.y * 0.017 - Time * 0.5) * sin(c.x * 0.006 - c.y * 0.009 + Time * 0.23);
        float lit = Light * saturate(1.15 - length(c - Pointer / Dpi) / 150.0);
        float dotted = saturate(0.5 - (length(dip - c) - 1.0 - 1.5 * lit) * Dpi);
        float3 ink = Hash(cell) > 0.8 ? Spark : Ink;
        float3 grey = lerp(Ground, dot(Ground, 1.0) > 1.5 ? 0.0 : 1.0, 0.17 + 0.15 * swell);
        colour = lerp(Ground, lerp(grey, ink, saturate(lit * 1.4)), dotted * Strength);
    }
    else
    {
        float glow = saturate(1.0 - length(p) / 535.0);
        colour = lerp(colour, Ink, glow * glow * (3.0 - 2.0 * glow) * 0.075 * Strength);
        float sum = Dust(dip, Time) + (Kind == 0 ? Orbit(at.xy, p, unit, w) : Flower(p, unit, w));
        colour = lerp(colour, lerp(Ink, Spark, torch * 0.6), saturate(sum * Strength * (1.0 + 1.7 * torch)));
    }
    // Noise finer than a colour step keeps the glow free of rings.
    colour += (Hash(at.xy + frac(Time) * 61.0) - 0.5) / 255.0;
    return float4(saturate(colour) * bare, bare);
}
