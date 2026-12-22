# 2. One set of WGSL shaders, drawn with Metal and Direct3D 11

10 December 2026 for Metal, 19 December 2026 for Direct3D 11

**The problem.** Snow has to look and settle the same on both systems, and the whole agent may use 50 ms/s.

**The numbers.** The same scene, 3,000 flakes at 30 frames a second on the same surfaces:

| | CPU |
|---|---|
| Metal, called directly | 34 to 36 ms/s |
| `wgpu` | 68 to 69 ms/s |
| `wgpu`, after we fixed how we allocated buffers | 55 to 56 ms/s |

**The decision.** The shaders are written once in WGSL. The build turns them into Metal and HLSL with `naga`. Each system gets a thin renderer of its own: Metal on the Mac and Direct3D 11 on Windows.

Direct3D 11 is enough because shader model 5 has the compute shaders and atomics that the piles need. The driver also tracks resource states, and the software renderer lets the pixel tests run in CI without a graphics card.

**The cost.** There are two renderers to maintain. The buffer layouts, the parameters and the rules live in `effects-render`, so what's written twice is mostly plumbing. A test compares every Rust struct with its WGSL counterpart.

The spikes behind these numbers were deleted once the decision had settled. They're in the Git history, in `crates/platform-mac/examples`.
