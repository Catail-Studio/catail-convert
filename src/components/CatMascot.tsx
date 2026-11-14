// The cat in the box, Catail's cat: it breathes and follows the pointer with its eyes while
// idle, raises its paws when files are dragged over, digs in a dust cloud while converting and
// jumps out holding the result when done. The pictures follow the chosen cat (cat-art.css).
import { FileCheck2, FileInput } from "lucide-react";
import { useEffect, useRef, type CSSProperties } from "react";
import boxFront from "../assets/cats/box-front.png";
import boxHead from "../assets/cats/box-head.png";
import footLeft from "../assets/cats/foot-left.png";
import footRight from "../assets/cats/foot-right.png";
import standingBody from "../assets/cats/standing-body.png";

export type MascotState = "idle" | "dragover" | "converting" | "success";

interface Props {
  state: MascotState;
  /** 0-100 while converting. */
  progress?: number;
  /** Width in pixels. */
  size?: number;
  className?: string;
}

export function CatMascot({ state, progress = 0, size = 220, className = "" }: Props) {
  const ref = useRef<HTMLDivElement>(null);

  // The eyes (and a little of the head) follow the pointer.
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    let frame = 0;
    const onMove = (e: PointerEvent) => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        const r = el.getBoundingClientRect();
        const x = Math.max(-1, Math.min(1, (e.clientX - (r.left + r.width / 2)) / (r.width * 1.4)));
        const y = Math.max(-1, Math.min(1, (e.clientY - (r.top + r.height * 0.35)) / (r.height * 1.4)));
        el.style.setProperty("--look-x", x.toFixed(3));
        el.style.setProperty("--look-y", y.toFixed(3));
      });
    };
    window.addEventListener("pointermove", onMove);
    return () => {
      window.removeEventListener("pointermove", onMove);
      cancelAnimationFrame(frame);
    };
  }, []);

  return (
    <div
      ref={ref}
      className={`mascot mascot--${state} ${className}`}
      style={{ "--mascot-w": `${size}px` } as CSSProperties}
      aria-hidden="true"
    >
      <div className="mascot__glow" />
      <div className="mascot__stage">
        {state === "success" && (
          <div className="mascot__jumper">
            <img className="mascot__body" src={standingBody} alt="" draggable={false} />
            <span className="mascot__file">
              <FileCheck2 strokeWidth={2.2} />
            </span>
            <span className="mascot__purr mascot__purr--1" />
            <span className="mascot__purr mascot__purr--2" />
            <span className="mascot__purr mascot__purr--3" />
          </div>
        )}
        <span className="mascot__head">
          {/* One picture cut in three, so the ears can move on their own. */}
          <img className="mascot__skull" src={boxHead} alt="" draggable={false} />
          <img className="mascot__ear mascot__ear--left" src={boxHead} alt="" draggable={false} />
          <img className="mascot__ear mascot__ear--right" src={boxHead} alt="" draggable={false} />
          <span className="mascot__glint mascot__glint--left" />
          <span className="mascot__glint mascot__glint--right" />
          <span className="mascot__lid mascot__lid--left" />
          <span className="mascot__lid mascot__lid--right" />
        </span>
        <img className="mascot__paw mascot__paw--left" src={footLeft} alt="" draggable={false} />
        <img className="mascot__paw mascot__paw--right" src={footRight} alt="" draggable={false} />
        <img className="mascot__front" src={boxFront} alt="" draggable={false} />
        <span className="mascot__plain">
          <FileInput strokeWidth={1.8} />
        </span>
        {state === "converting" && (
          <span className="mascot__dust">
            {Array.from({ length: 7 }, (_, i) => (
              <span key={i} className="mascot__puff" style={{ "--i": i } as CSSProperties} />
            ))}
          </span>
        )}
      </div>
      {state === "converting" && <div className="mascot__pct">{Math.round(progress)}%</div>}
    </div>
  );
}
