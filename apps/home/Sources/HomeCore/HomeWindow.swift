import CoreGraphics

public enum HomeWindow {
    public static let width: CGFloat = 520
    public static let minHeight: CGFloat = 420
    public static let idealHeight: CGFloat = 760
    public static let screenMargin: CGFloat = 24

    /// Computes the opening window frame in AppKit coordinates (origin bottom-left).
    /// Preserves the saved top edge where possible, then clamps fully inside the usable area.
    public static func openingFrame(saved: CGRect?, visible: CGRect) -> CGRect {
        let margin = visible.height > screenMargin * 2 ? screenMargin : 0
        let usableMinY = visible.minY + margin
        let usableMaxY = visible.maxY - margin
        let usableHeight = max(1, usableMaxY - usableMinY)
        let width = min(Self.width, max(1, visible.width))

        guard let saved else {
            let height = min(idealHeight, usableHeight)
            let x = visible.minX + floor((visible.width - width) / 2)
            let y = usableMinY + floor((usableHeight - height) / 2)
            return CGRect(x: x, y: y, width: width, height: height)
        }

        let height = min(max(saved.height, idealHeight), usableHeight)
        let maxX = max(visible.minX, visible.maxX - width)
        let x = min(max(saved.minX, visible.minX), maxX)
        let desiredY = saved.maxY - height
        let maxYOrigin = max(usableMinY, usableMaxY - height)
        let y = min(max(desiredY, usableMinY), maxYOrigin)
        return CGRect(x: x, y: y, width: width, height: height)
    }
}
