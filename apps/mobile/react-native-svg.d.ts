declare module "react-native-svg" {
  import { ComponentType } from "react";
  import { ViewProps } from "react-native";

  interface SvgProps extends ViewProps {
    width?: number | string;
    height?: number | string;
    viewBox?: string;
    fill?: string;
  }

  interface PathProps {
    d?: string;
    fill?: string;
    stroke?: string;
    strokeWidth?: number | string;
    strokeLinecap?: string;
    strokeLinejoin?: string;
  }

  export const Svg: ComponentType<SvgProps>;
  export const Path: ComponentType<PathProps>;
  export default Svg;
}
