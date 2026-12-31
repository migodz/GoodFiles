import { useDialogs } from "./dialogs";

/** Empty until one of them is needed. */
export function DialogHost() {
  const Consent = useDialogs((state) => state.Consent);
  const Cloud = useDialogs((state) => state.Cloud);
  return (
    <>
      {Cloud && <Cloud />}
      {Consent && <Consent />}
    </>
  );
}
