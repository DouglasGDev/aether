import { useCallback, useEffect, useRef, useState } from "react";
import { Icon } from "./Icon";

interface Props { onClose: () => void }

function formatarTempo(ms: number): string {
  const totalSeg = Math.floor(ms / 1000);
  const h = Math.floor(totalSeg / 3600);
  const m = Math.floor((totalSeg % 3600) / 60);
  const s = totalSeg % 60;
  const cent = Math.floor((ms % 1000) / 10);
  if (h > 0) return `${h}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}.${String(cent).padStart(2, "0")}`;
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}.${String(cent).padStart(2, "0")}`;
}

export function TimerDialog({ onClose }: Props) {
  const [modo, setModo] = useState<"cronometro" | "timer">("cronometro");
  const [ms, setMs] = useState(0);
  const [rodando, setRodando] = useState(false);
  const [timerInput, setTimerInput] = useState({ m: 5, s: 0 });
  const [timerRestante, setTimerRestante] = useState(0);
  const [timerAcabou, setTimerAcabou] = useState(false);
  const [voltas, setVoltas] = useState<number[]>([]);
  const inicioRef = useRef(0);
  const frameRef = useRef(0);

  const tick = useCallback(() => {
    if (modo === "cronometro") {
      setMs(Date.now() - inicioRef.current);
    } else {
      const restante = timerInput.m * 60000 + timerInput.s * 1000 - (Date.now() - inicioRef.current);
      if (restante <= 0) {
        setTimerRestante(0);
        setRodando(false);
        setTimerAcabou(true);
        return;
      }
      setTimerRestante(restante);
    }
    frameRef.current = requestAnimationFrame(tick);
  }, [modo, timerInput]);

  useEffect(() => {
    if (rodando) frameRef.current = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frameRef.current);
  }, [rodando, tick]);

  const iniciar = () => {
    inicioRef.current = Date.now();
    setRodando(true);
    setTimerAcabou(false);
    if (modo === "cronometro") { setMs(0); setVoltas([]); }
  };

  const parar = () => {
    setRodando(false);
    cancelAnimationFrame(frameRef.current);
  };

  const resetar = () => {
    parar();
    setMs(0);
    setVoltas([]);
    setTimerAcabou(false);
  };

  const volta = () => {
    if (rodando && modo === "cronometro") {
      setVoltas((v) => [...v, ms]);
    }
  };

  const display = modo === "cronometro" ? ms : (rodando || timerRestante > 0 ? timerRestante : timerInput.m * 60000 + timerInput.s * 1000);

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-card timer-dialog" onClick={(e) => e.stopPropagation()}>
        <div className="modal-header">
          <h2><Icon name="relogio" />{modo === "cronometro" ? "Cronômetro" : "Timer"}</h2>
          <button type="button" className="icon-only" onClick={onClose}><Icon name="cross" /></button>
        </div>

        <div className="timer-tabs">
          <button className={modo === "cronometro" ? "active" : ""} onClick={() => { setModo("cronometro"); resetar(); }}>
            Cronômetro
          </button>
          <button className={modo === "timer" ? "active" : ""} onClick={() => { setModo("timer"); resetar(); }}>
            Timer
          </button>
        </div>

        <div className="timer-display">
          <span className={timerAcabou ? "timer-finished" : ""}>{formatarTempo(display)}</span>
        </div>

        {modo === "timer" && !rodando && timerRestante === 0 && (
          <div className="timer-input-row">
            <label>
              Min
              <input type="number" min={0} max={999} value={timerInput.m} onChange={(e) => setTimerInput((t) => ({ ...t, m: parseInt(e.target.value) || 0 }))} />
            </label>
            <label>
              Seg
              <input type="number" min={0} max={59} value={timerInput.s} onChange={(e) => setTimerInput((t) => ({ ...t, s: parseInt(e.target.value) || 0 }))} />
            </label>
          </div>
        )}

        <div className="timer-controls">
          {!rodando ? (
            <button className="timer-btn start" onClick={iniciar}>
              <Icon name="play" /> Iniciar
            </button>
          ) : (
            <button className="timer-btn stop" onClick={parar}>
              <Icon name="stop" /> Pausar
            </button>
          )}
          {rodando && modo === "cronometro" && (
            <button className="timer-btn lap" onClick={volta}>
              <Icon name="volta" /> Volta
            </button>
          )}
          <button className="timer-btn reset" onClick={resetar}>
            <Icon name="refresh" /> Resetar
          </button>
        </div>

        {voltas.length > 0 && (
          <div className="timer-laps">
            {voltas.map((v, i) => (
              <div key={i} className="timer-lap">
                <span>Volta {i + 1}</span>
                <span>{formatarTempo(v)}</span>
                {i > 0 && <span className="timer-lap-diff">+{formatarTempo(v - voltas[i - 1])}</span>}
              </div>
            ))}
          </div>
        )}

        {timerAcabou && (
          <div className="timer-alert">
            <Icon name="warning" /> Tempo esgotado!
          </div>
        )}
      </div>
    </div>
  );
}
