import { useEffect, useRef, useState } from "react";

interface BackgroundStageProps {
  art: string;
  isHome: boolean;
  motionEnabled: boolean;
}

interface Layer {
  id: number;
  art: string;
}

const embers = [
  { left: "63%", top: "29%", size: 3, delay: 0, duration: 9 },
  { left: "72%", top: "44%", size: 2, delay: 1.8, duration: 11 },
  { left: "84%", top: "34%", size: 3, delay: 3.2, duration: 13 },
  { left: "57%", top: "59%", size: 2, delay: 0.7, duration: 10 },
  { left: "91%", top: "61%", size: 2, delay: 2.4, duration: 12 },
  { left: "78%", top: "72%", size: 3, delay: 4.2, duration: 14 },
  { left: "49%", top: "38%", size: 2, delay: 5.1, duration: 11 },
  { left: "67%", top: "18%", size: 2, delay: 2.9, duration: 12 },
];

export function BackgroundStage({ art, isHome, motionEnabled }: BackgroundStageProps) {
  const stageRef = useRef<HTMLDivElement>(null);
  const layerId = useRef(1);
  const currentArt = useRef(art);
  const [layers, setLayers] = useState<Layer[]>([{ id: 0, art }]);

  useEffect(() => {
    if (currentArt.current === art) return;
    currentArt.current = art;
    setLayers((previous) => [
      ...previous.slice(-1),
      { id: layerId.current++, art },
    ]);
    const timer = window.setTimeout(() => {
      setLayers((previous) => previous.slice(-1));
    }, 1100);
    return () => window.clearTimeout(timer);
  }, [art]);

  useEffect(() => {
    if (!motionEnabled) {
      stageRef.current?.style.setProperty("--px", "0");
      stageRef.current?.style.setProperty("--py", "0");
      return;
    }

    let frame = 0;
    const handlePointerMove = (event: PointerEvent) => {
      window.cancelAnimationFrame(frame);
      frame = window.requestAnimationFrame(() => {
        const x = event.clientX / window.innerWidth - 0.5;
        const y = event.clientY / window.innerHeight - 0.5;
        stageRef.current?.style.setProperty("--px", x.toFixed(3));
        stageRef.current?.style.setProperty("--py", y.toFixed(3));
      });
    };

    window.addEventListener("pointermove", handlePointerMove, { passive: true });
    return () => {
      window.cancelAnimationFrame(frame);
      window.removeEventListener("pointermove", handlePointerMove);
    };
  }, [motionEnabled]);

  return (
    <div
      ref={stageRef}
      className={`background-stage absolute inset-0 overflow-hidden ${
        isHome ? "is-home" : "is-inner"
      } ${motionEnabled ? "" : "motion-off"}`}
      aria-hidden="true"
    >
      <div className="stage-art absolute -inset-[2.5%]">
        {layers.map((layer, index) => (
          <img
            key={layer.id}
            src={layer.art}
            alt=""
            draggable={false}
            className={`stage-image absolute inset-0 size-full object-cover ${
              index === layers.length - 1 && layers.length > 1 ? "stage-image-enter" : ""
            }`}
          />
        ))}
      </div>

      <div className="stage-atmosphere absolute inset-0" />
      <div className="stage-color-grade absolute inset-0" />
      <div className="stage-grain absolute inset-0 opacity-[0.075]" />
      <div className="stage-vignette absolute inset-0" />

      {motionEnabled && (
        <div className="pointer-events-none absolute inset-0">
          {embers.map((ember, index) => (
            <i
              key={index}
              className="scene-ember absolute rounded-full bg-[#d9ff9d]"
              style={{
                left: ember.left,
                top: ember.top,
                width: ember.size,
                height: ember.size,
                animationDelay: `${ember.delay}s`,
                animationDuration: `${ember.duration}s`,
              }}
            />
          ))}
        </div>
      )}
    </div>
  );
}
