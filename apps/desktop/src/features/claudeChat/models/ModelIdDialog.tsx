import { useTranslation } from 'react-i18next';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import type { ModelChoice } from '../modelCatalog';
import { ModelIdForm } from './ModelIdForm';

/** Asks for a model by its id: one the list does not have can be used too. */
export function ModelIdDialog({
  rows,
  onPick,
  ...props
}: ModalProps & {
  rows: readonly ModelChoice[];
  onPick: (id: string) => void;
}) {
  const { t } = useTranslation();
  return (
    <Sheet
      {...props}
      size="small"
      title={t('chat.model.idTitle')}
      description={t('chat.model.idAbout')}
    >
      {(close) => (
        <ModelIdForm
          rows={rows}
          onCancel={close}
          onPick={(id) => {
            close();
            onPick(id);
          }}
        />
      )}
    </Sheet>
  );
}
