# 5. Colour is premultiplied after encoding

10 December 2026

**The problem.** Soft edges came out too bright. A flake at 18% opacity looked like 46% over black.

**What we found.** The textbook approach is to blend in linear light and let the texture format encode the result. But the macOS compositor blends the encoded bytes and expects them to be premultiplied. In our first pipeline, 99.9% of the translucent pixels had a colour larger than their alpha, which can't happen in a valid premultiplied image.

**The decision.**

- Shaders compute in linear Display P3 and write `(encode(colour) * alpha, alpha)`.
- The surface is `BGRA8Unorm` without the sRGB variant, so nothing encodes a second time.
- The surface is tagged as Display P3. Without a tag, macOS reads the values in the display's own colour space.

**How we keep it.** A pixel whose colour is larger than its alpha is an error. The off-screen tests count them, and so does `agent --measure` on the surface that is on screen.

**The cost.** Blending inside the overlay happens in encoded space as well. It isn't physically right, but it matches how the rest of the desktop is drawn.
