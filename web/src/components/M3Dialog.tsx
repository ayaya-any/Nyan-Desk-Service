import { ShieldAlert } from 'lucide-react';

interface ConfirmDialogProps {
  open: boolean;
  title: string;
  description: string;
  confirmLabel?: string;
  danger?: boolean;
  busy?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}

export function ConfirmDialog({
  open,
  title,
  description,
  confirmLabel = '确认执行',
  danger = false,
  busy = false,
  onConfirm,
  onCancel,
}: ConfirmDialogProps) {
  if (!open) return null;

  return (
    <div className="m3-dialog-backdrop" role="dialog" aria-modal="true" onClick={onCancel}>
      <div className="m3-dialog" onClick={(e) => e.stopPropagation()}>
        <div style={{ display: 'flex', alignItems: 'center', gap: 12 }}>
          <div
            className="m3-kpi-icon"
            style={
              danger
                ? {
                    backgroundColor: 'var(--md-sys-color-error-container)',
                    color: 'var(--md-sys-color-on-error-container)',
                  }
                : undefined
            }
          >
            <ShieldAlert size={20} />
          </div>
          <h3 className="m3-dialog-title">{title}</h3>
        </div>
        <p className="m3-dialog-body">{description}</p>
        <div className="m3-dialog-actions">
          <button type="button" className="m3-btn m3-btn-text" onClick={onCancel} disabled={busy}>
            取消
          </button>
          <button
            type="button"
            className={`m3-btn ${danger ? 'm3-btn-danger' : 'm3-btn-filled'}`}
            onClick={onConfirm}
            disabled={busy}
          >
            {busy ? '执行中…' : confirmLabel}
          </button>
        </div>
      </div>
    </div>
  );
}
