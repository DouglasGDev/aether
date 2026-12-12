import { useCallback, useEffect, useState } from "react";
import { api, message } from "../lib/api";
import type { InfoSistema, InfoRede, ProcessoInfo } from "../lib/types";
import { Icon } from "./Icon";

interface Props {
  onClose: () => void;
}

export function SystemPanel({ onClose }: Props) {
  const [info, setInfo] = useState<InfoSistema | null>(null);
  const [rede, setRede] = useState<InfoRede | null>(null);
  const [processos, setProcessos] = useState<ProcessoInfo[]>([]);
  const [aba, setAba] = useState<"sistema" | "rede" | "processos">("sistema");

  const carregar = useCallback(async () => {
    try {
      const [i, r, p] = await Promise.all([
        api.sistemaInfo(),
        api.sistemaRede(),
        api.sistemaProcessos(),
      ]);
      setInfo(i);
      setRede(r);
      setProcessos(p);
    } catch (e) {
      console.error(message(e));
    }
  }, []);

  useEffect(() => {
    void carregar();
    const interval = setInterval(() => void carregar(), 5000);
    return () => clearInterval(interval);
  }, [carregar]);

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-card system-panel" onClick={(e) => e.stopPropagation()}>
        <div className="modal-header">
          <h2>
            <Icon name="info" />
            Sistema
          </h2>
          <button type="button" className="icon-only" onClick={onClose} aria-label="Fechar">
            <Icon name="cross" />
          </button>
        </div>

        <div className="system-tabs">
          <button
            className={aba === "sistema" ? "active" : ""}
            onClick={() => setAba("sistema")}
          >
            <Icon name="cpu" />
            Hardware
          </button>
          <button
            className={aba === "rede" ? "active" : ""}
            onClick={() => setAba("rede")}
          >
            <Icon name="rede" />
            Rede
          </button>
          <button
            className={aba === "processos" ? "active" : ""}
            onClick={() => setAba("processos")}
          >
            <Icon name="processos" />
            Processos
          </button>
        </div>

        <div className="system-content">
          {aba === "sistema" && info && (
            <div className="system-grid">
              <div className="system-card">
                <div className="system-card-label">CPU</div>
                <div className="system-card-value">{info.cpu_nome}</div>
                <div className="system-card-detail">{info.cpu_cores} cores</div>
              </div>

              <div className="system-card">
                <div className="system-card-label">Memória RAM</div>
                <div className="system-card-value">
                  {(info.ram_uso_mb / 1024).toFixed(1)} / {(info.ram_total_mb / 1024).toFixed(1)} GB
                </div>
                <div className="system-bar">
                  <div
                    className="system-bar-fill"
                    style={{ width: `${Math.min(info.ram_pct, 100)}%` }}
                  />
                </div>
                <div className="system-card-detail">{info.ram_pct.toFixed(1)}% em uso</div>
              </div>

              {info.discos.map((disco) => (
                <div key={disco.letra} className="system-card">
                  <div className="system-card-label">
                    {disco.letra} {disco.nome}
                  </div>
                  <div className="system-card-value">
                    {disco.livre_gb.toFixed(1)} GB livres
                  </div>
                  <div className="system-bar">
                    <div
                      className="system-bar-fill"
                      style={{ width: `${Math.min(disco.uso_pct, 100)}%` }}
                    />
                  </div>
                  <div className="system-card-detail">
                    {disco.uso_pct.toFixed(1)}% de {disco.total_gb.toFixed(1)} GB
                  </div>
                </div>
              ))}
            </div>
          )}

          {aba === "rede" && rede && (
            <div className="system-grid">
              {rede.interfaces.length === 0 && (
                <p className="system-empty">Nenhuma interface de rede detectada</p>
              )}
              {rede.interfaces.map((iface, i) => (
                <div key={i} className="system-card">
                  <div className="system-card-label">
                    <Icon name={iface.tipo === "wifi" ? "wifi" : "cabo"} />
                    {iface.nome}
                  </div>
                  <div className="system-card-value">{iface.ip || "Sem IP"}</div>
                  <div className="system-card-detail">
                    {iface.tipo} {iface.ativa ? "• ativa" : "• inativa"}
                  </div>
                </div>
              ))}
            </div>
          )}

          {aba === "processos" && (
            <div className="system-process-list">
              <div className="system-process-header">
                <span>PID</span>
                <span>Nome</span>
                <span>Memória</span>
              </div>
              {processos.map((proc) => (
                <div key={proc.pid} className="system-process-row">
                  <span className="system-process-pid">{proc.pid}</span>
                  <span className="system-process-name">{proc.nome}</span>
                  <span className="system-process-mem">{proc.memoria_mb.toFixed(1)} MB</span>
                </div>
              ))}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
