export function DangerFixture() {
  return <div dangerouslySetInnerHTML={{ __html: "<b>unsafe</b>" }} />;
}
