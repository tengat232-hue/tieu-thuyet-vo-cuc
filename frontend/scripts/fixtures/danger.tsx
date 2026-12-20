export default function Danger() {
  return <div dangerouslySetInnerHTML={{ __html: "<b>x</b>" }} />;
}
