import CoreGraphics
import Foundation
import ImageIO

let args = CommandLine.arguments
guard (2...3).contains(args.count) else {
    fputs("Usage: swift scripts/art/star-fir.swift StarFir.bgra [preview.png]\n", stderr)
    exit(1)
}

let scale = 3
let width = 2 * 80 * scale
let height = 116 * scale
let context = CGContext(
    data: nil, width: width, height: height, bitsPerComponent: 8,
    bytesPerRow: width * 4, space: CGColorSpace(name: CGColorSpace.displayP3)!,
    bitmapInfo: CGBitmapInfo.byteOrder32Little.rawValue | CGImageAlphaInfo.premultipliedFirst.rawValue)!
context.clear(CGRect(x: 0, y: 0, width: width, height: height))

// Dock coordinates run downward from the origin at (32, 112) in each cell.
context.translateBy(x: 0, y: CGFloat(height))
context.scaleBy(x: CGFloat(scale), y: -CGFloat(scale))
context.translateBy(x: 32, y: 112)
Fir(c: context, back: true).draw()
context.translateBy(x: 80, y: 0)
Fir(c: context, back: false).draw()

try Data(bytes: context.data!, count: height * context.bytesPerRow)
    .write(to: URL(fileURLWithPath: args[1]), options: .atomic)
if args.count == 3 {
    let url = URL(fileURLWithPath: args[2]) as CFURL
    let output = CGImageDestinationCreateWithURL(url, "public.png" as CFString, 1, nil)!
    CGImageDestinationAddImage(output, context.makeImage()!, nil)
    precondition(CGImageDestinationFinalize(output))
}

private struct Fir {
    let c: CGContext
    let back: Bool

    private func P(_ x: Double, _ y: Double) -> CGPoint { CGPoint(x: x, y: y) }

    // Each whorl has its own overhang, ridge and snow line, from the skirt up.
    private struct Bough {
        let y, h, left, right, ridge, dip, pitch: Double
        init(_ y: Double, _ h: Double, _ left: Double, _ right: Double,
             _ ridge: Double, _ dip: Double, _ pitch: Double) {
            self.y = y; self.h = h; self.left = left; self.right = right
            self.ridge = ridge; self.dip = dip; self.pitch = pitch
        }
    }
    private static let boughs = [
        Bough(-43, 39, 26.0, 26.3,  0.06, 0.72, -0.05),
        Bough(-65, 40, 24.2, 23.8, -0.15, 0.79,  0.032),
        Bough(-83, 38, 20.5, 17.8, -0.06, 0.72, -0.038),
        Bough(-98, 34, 13.8, 15.8,  0.10, 0.74,  0.065),
        Bough(-107,26,  9.8,  8.8, -0.14, 0.70, -0.028)
    ]

    private func face(_ rgb: Int, _ v: CGPoint...) {
        let r = Double(rgb >> 16), g = Double((rgb >> 8) & 255), b = Double(rgb & 255)
        if back {
            c.setFillColor(red: (0.69*r + 19)/255, green: (0.73*g + 29)/255,
                           blue: (0.78*b + 37)/255, alpha: 1)
        } else {
            c.setFillColor(red: r/255, green: g/255, blue: b/255, alpha: 1)
        }
        c.beginPath()
        c.addLines(between: v)
        c.closePath()
        c.fillPath()
    }

    func draw() {
        c.saveGState()
        defer { c.restoreGState() }
        if back {
            face(0x6e87b3, P(-18,-0.6),P(21,-1.5),P(27,-0.1),
                 P(14,0.9),P(8,2.3),P(-4,1.45))
            face(0xadc7e6, P(-18,-0.6),P(-8,-2),P(10,-0.3),
                 P(9,1.25),P(-6,0.9))
            face(0xd7e9fa, P(-11,-1.5),P(6,-3.7),P(23,-1.2),
                 P(17,0.15),P(4,0.3))
        }
        c.translateBy(x: back ? -1 : 15, y: 0)
        if back { c.scaleBy(x: 0.74, y: 0.74) }
        foot()
        if back { c.scaleBy(x: -0.83, y: 1) }

        face(0x142939, P(-3,-46), P(2,-52), P(3.9,-2), P(-4.7,-2))
        face(0x5f5962, P(-3,-16), P(-0.6,-14), P(-2.5,-2), P(-4.7,-2))
        face(0x102d42, P(0,-94), P(11.4,-73.5), P(10.4,-70.2), P(13.1,-54.8),
             P(11.2,-55.5), P(16.4,-37), P(13.2,-38), P(17.8,-18), P(7.4,-10), P(0,-11))
        face(0x184453, P(7,-76), P(11.4,-73.5), P(10.4,-70.2), P(7.6,-71.3))
        face(0x194753, P(8,-62), P(13.1,-54.8), P(11.2,-55.5), P(7.8,-57.3))
        for (i, b) in Self.boughs.enumerated() {
            branch(i, b)
        }
    }

    private func foot() {
        let a = P(-22.8, -1), b = P(-15,-4.9), d = P(-3,-7.2), e = P(7,-12.9)
        let f = P(13,-5.8), g = P(22,0), h = P(6,0), j = P(-14,-0.35)
        face(0x89add1, a,b,d,e,f,g,h,j)
        face(0xe0f2ff, a,b,d,P(-4,-3.1),j)
        face(0xb9d5e8, j,P(-4,-3.1),f,g,h)
        face(0xe9f8ff, P(4,-2.9),P(7.5,-5.4),f,g,P(11,-1))
        face(0xc2d7ee, P(7.5,-5.4),e,f)
        face(0xa4bfdf, P(-7,-3.2),e,P(4,-2.9))
    }

    private func branch(_ i: Int, _ b: Bough) {
        let ridge = b.ridge
        let tip = b.dip
        let top = i == 4
        func P(_ x: Double, _ v: Double) -> CGPoint {
            let width = x < 0 ? b.left : b.right
            let lean = (top ? 2.5 : (i == 2 ? -1.2 : 0)) * max(0, 1 - 1.28*v)
            return CGPoint(x: x * width + lean, y: b.y + b.h * (v + x*b.pitch))
        }
        let a = P(0,0)
        let fall = [-0.02, 0.045, -0.03, 0.035, -0.04][i]
        let l = P(-1,0.73), r = P(1,0.72)
        let l1 = P(-0.74,0.835+fall), l2 = P(-0.48,0.79)
        let l3 = P(-0.58,0.91-fall), l4 = P(ridge-0.22,0.89)
        let mid = P(ridge-0.055,1)
        let r4 = P(ridge+0.26,0.89), r3 = P(0.55,0.92+fall)
        let r2 = P(0.47,0.80), r1 = P(0.75,0.83-fall)
        let ll = P(top ? -0.49 : -0.65,top ? 0.405 : 0.46)
        let rr = P(top ? 0.51 : 0.62, top ? 0.43 : 0.48)
        let n = P(ridge,0.46)
        // The solid base keeps antialiased facet seams opaque.
        face(0x102f42, a,ll,l,l1,l2,l3,l4,mid,r4,r3,r2,r1,r,rr)
        face(0x206661, ll,l,l1,l2,l3,l4,n)
        face(0x398f7e, l,P(-0.55,0.58),l1)
        face(0x154859, l1,n,l2)
        face(0x29756b, l3,n,l4)
        face(0x225865, n,l4,mid)
        face(0x143d50, n,mid,r4,r3)
        face(0x206673, n,r3,r2)
        face(0x174959, n,r2,r1,r,rr)
        face(0x236877, r1,r,rr)
        face(0x123447, P(ridge,tip),r4,r2)
        face(0x3c9785, P(-0.37,0.59),l3,P(ridge-0.16,0.77))
        face(0x164b4f, l3,P(ridge-0.15,0.80),l4)
        face(0x20616a, P(ridge-0.13,0.76),l4,mid)
        face(0x113043, r3,P(0.30,0.76),r4)
        if !top {
            face(0x327f78, l1,P(-0.86,0.87+fall),P(-0.61,0.755),P(-0.8,0.74))
            face(0x124056, r1,P(0.86,0.85-fall),P(0.81,0.75),P(0.62,0.72))
            face(0x174556, P(ridge-0.22,0.85),P(ridge-0.27,0.95),mid)
        }

        // Broken ledges of powder. The downturned central lip casts a blue shadow.
        let ls = P(-0.83,0.565+fall), rs = P(0.79,0.545-fall)
        let lipL = P(-0.98,0.655+fall*0.5), lipR = P(0.96,0.63-fall*0.5)
        let hood = top ? P(-0.28,0.13) : P(-0.42,0.34)
        let crest = top ? P(0.17,0.06) : P(0.29,0.22)
        let x = P(-0.71,0.76+fall), y = P(-0.43,0.68-fall)
        let u = P(ridge-0.24,tip-0.08), v = P(ridge-0.07,tip+0.067)
        let w = P(ridge+0.13,tip+0.025), z = P(ridge+0.35,tip-0.087)
        let q = P(0.68,0.68-fall), s = P(0.86,0.735-fall)
        let fold = P(ridge-0.12, top ? 0.31 : 0.54)
        let cut = P(ridge+0.08,tip-0.065)
        let shoulder = P(0.43,top ? 0.29 : 0.46)
        face(0x567eab, a,hood,ll,ls,lipL,l,x,y,u,v,w,z,q,s,r,lipR,rs,rr,crest)
        face(0x97c0d9, l,x,y,u,v,w,cut,fold,ll)
        face(0xd3ebf6, a,ll,ls,l,P(-0.68,0.68),u,cut,shoulder)
        face(0xe9f8ff, a,hood,ll,ls,P(-0.46,0.52),fold)
        face(0xf5fdff, l,lipL,ls,P(-0.46,0.52),P(-0.68,0.68))
        face(0xa6cdda, P(-0.68,0.68),P(-0.46,0.52),u)
        face(0xf6ffff, fold,u,P(ridge-0.10,tip),cut)
        face(0xc9e5f7, u,v,w,cut,P(ridge-0.10,tip))
        face(0x93b9e0, a,fold,cut,z,shoulder)
        face(0x80a2ce, a,crest,shoulder,cut,P(ridge,tip-0.16))
        face(0x739ec3, cut,w,z)
        face(0x7696c5, a,shoulder,z,q,rs,rr,crest)
        face(0xaacde1, shoulder,z,P(0.65,0.61),rs)
        face(0xd2ecf7, P(0.65,0.61),rs,lipR,r,s)
        face(0x7b9fc8, q,P(0.65,0.61),s)
        if !top {
            let peak = P(-0.40,0.485+fall)
            face(0xcbdfef, ll,peak,fold,P(-0.18,0.32))
            face(0xa8c4e1, peak,fold,P(0.1,0.31))
            face(0xd9eef5, peak,ls,P(-0.46,0.52),fold)
            face(0x7fa0c8, P(0.1,0.38),fold,P(0.29,0.53),shoulder)
        }
    }

}
