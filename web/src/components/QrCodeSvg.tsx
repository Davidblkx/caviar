import { useMemo } from "react";
import QRCode from "qrcode";

/** Light modules the QR standard requires around a code. */
const QUIET = 4;

/** A QR code as crisp SVG, always black on white so it scans in the dark theme too. */
export default function QrCodeSvg({
  value,
  size = 220,
  className = "",
  ariaLabel = "QR code",
}: {
  value: string;
  size?: number;
  className?: string;
  ariaLabel?: string;
}) {
  const qr = useMemo(() => {
    try {
      const { modules } = QRCode.create(value, { errorCorrectionLevel: "M" });
      const path: string[] = [];
      for (let row = 0; row < modules.size; row += 1) {
        for (let col = 0; col < modules.size; col += 1) {
          if (modules.get(row, col)) path.push(`M${col},${row}h1v1h-1z`);
        }
      }
      return { size: modules.size, path: path.join("") };
    } catch {
      return null; // Empty, or more text than a QR code can hold.
    }
  }, [value]);

  if (!qr) return <p className="text-xs text-accent-red">This text does not fit in a QR code.</p>;
  const full = qr.size + QUIET * 2;
  return (
    <svg
      width={size}
      height={size}
      viewBox={`${-QUIET} ${-QUIET} ${full} ${full}`}
      shapeRendering="crispEdges"
      role="img"
      aria-label={ariaLabel}
      className={`shrink-0 rounded-md bg-white ${className}`}
    >
      <path d={qr.path} fill="#000000" />
    </svg>
  );
}
