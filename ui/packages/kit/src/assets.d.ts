declare module "*.svg?raw" {
  const text: string;
  export default text;
}
declare module "*.module.css" {
  const names: Readonly<Record<string, string>>;
  export default names;
}
declare module "*.css";
