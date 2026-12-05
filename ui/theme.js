"use strict";
// Wears the user's T3 Code theme. The palette engine below is a port of T3 Code's
// own (apps/web/src/themePalette.ts, createVividThemeColors), so a custom theme
// made from a canvas and an accent gets the same colours here as in T3 Code.

// T3 Code's built-in palettes (packages/shared/src/themePalettes.ts).
const T3_BUILTIN_THEMES = {"t3-code":{"appearance":"light","colors":{"canvas":"#fcfcfc","surface":"#ffffff","surfaceRaised":"#fcfcfc","surfaceOverlay":"#ffffff","text":"#27272a","textMuted":"#71717b","border":"#e4e4e7","input":"#d4d4d8","focus":"#1b4ed8","accent":"#1b4ed8","accentForeground":"#ffffff","secondary":"#fafafa","secondaryForeground":"#27272a","muted":"#fafafa","mutedForeground":"#71717b","placeholder":"#71717b","iconMuted":"#71717b","error":"#fb2c36","errorForeground":"#c10007","errorSurface":"#fcebec","warning":"#fe9a00","warningForeground":"#bb4d00","warningSurface":"#fcf4e8","update":"#1b4ed8","updateForeground":"#1b4ed8","updateSurface":"#e0e6f7","accentSurface":"#f4f4f5","accentSurfaceForeground":"#18181b","codeBackground":"#ffffff","codeForeground":"#27272a","messageAction":"#1b4ed8","messageActionForeground":"#ffffff","sidebar":"#fafafa","sidebarForeground":"#27272a","sidebarMutedForeground":"#71717b","sidebarControlSurface":"#f4f4f5","sidebarRowHover":"#fcfcfc","sidebarRowActive":"#ffffff","sidebarRowSelected":"#ffffff","sidebarBorder":"#e4e4e7","toolbarBorder":"#e4e4e7"},"variants":{"dark":{"canvas":"#0a0a0a","surface":"#111111","surfaceRaised":"#111111","surfaceOverlay":"#111111","text":"#f5f5f5","textMuted":"#818181","border":"#191919","input":"#1e1e1e","focus":"#346bf1","accent":"#346bf1","accentForeground":"#ffffff","secondary":"#111111","secondaryForeground":"#f5f5f5","muted":"#111111","mutedForeground":"#818181","placeholder":"#818181","iconMuted":"#818181","error":"#fb414a","errorForeground":"#ff6467","errorSurface":"#301214","warning":"#fe9a00","warningForeground":"#ffb900","warningSurface":"#312108","update":"#346bf1","updateForeground":"#51a2ff","updateSurface":"#121b34","accentSurface":"#141414","accentSurfaceForeground":"#f5f5f5","codeBackground":"#111111","codeForeground":"#f5f5f5","messageAction":"#346bf1","messageActionForeground":"#ffffff","sidebar":"#000000","sidebarForeground":"#f1f3f7","sidebarMutedForeground":"#a3a3a3","sidebarControlSurface":"#0a0a0a","sidebarRowHover":"#131313","sidebarRowActive":"#1a1b1b","sidebarRowSelected":"#111111","sidebarBorder":"#141414","toolbarBorder":"#191919"}}},"ember":{"appearance":"light","colors":{"canvas":"oklch(0.976527 0.002685 60.725)","surface":"oklch(0.976527 0.002685 60.725)","surfaceRaised":"oklch(0.953321 0.002701 42.266)","surfaceOverlay":"oklch(0.936659 0.002879 29.96)","text":"oklch(0.222003 0.03479 328.979)","textMuted":"oklch(0.543023 0.017316 331.964)","border":"oklch(0.870631 0.013204 39.431)","input":"oklch(0.836213 0.017153 38.661)","focus":"oklch(0.552831 0.129438 44.656)","accent":"oklch(0.552831 0.129438 44.656)","accentForeground":"oklch(0.990339 0.008411 325.64)","secondary":"oklch(0.942267 0.01151 50.785)","secondaryForeground":"oklch(0.222003 0.03479 328.979)","muted":"oklch(0.950842 0.009273 51.528)","mutedForeground":"oklch(0.530413 0.018453 341.181)","placeholder":"oklch(0.532339 0.017796 331.748)","iconMuted":"oklch(0.543023 0.017316 331.964)","error":"oklch(0.637823 0.237287 25.436)","errorForeground":"oklch(0.509494 0.208583 28.513)","errorSurface":"oklch(0.941094 0.019938 19.375)","warning":"oklch(0.772406 0.172798 65.367)","warningForeground":"oklch(0.549154 0.156188 45.359)","warningSurface":"oklch(0.957148 0.020843 76.702)","update":"oklch(0.552831 0.129438 44.656)","updateForeground":"oklch(0.408647 0.091207 45.037)","updateSurface":"oklch(0.907902 0.020621 49.36)","accentSurface":"oklch(0.916502 0.01832 49.597)","accentSurfaceForeground":"oklch(0.222003 0.03479 328.979)","codeBackground":"oklch(0.959965 0.002668 47.512)","codeForeground":"oklch(0.222003 0.03479 328.979)","messageAction":"oklch(0.516323 0.161628 24.82)","messageActionForeground":"oklch(0.990339 0.008411 325.64)","sidebar":"oklch(0.942267 0.01151 50.785)","sidebarForeground":"oklch(0.222003 0.03479 328.979)","sidebarMutedForeground":"oklch(0.519146 0.019214 343.427)","sidebarControlSurface":"oklch(0.891332 0.011179 40.596)","sidebarRowHover":"oklch(0.894819 0.024151 49.073)","sidebarRowActive":"oklch(0.863104 0.032855 48.586)","sidebarRowSelected":"oklch(0.84723 0.037292 48.403)","sidebarBorder":"oklch(0.865593 0.011154 35.246)","toolbarBorder":"oklch(0.916502 0.01832 49.597)"},"variants":{"dark":{"canvas":"oklch(0.245899 0.019144 42.044)","surface":"oklch(0.245899 0.019144 42.044)","surfaceRaised":"oklch(0.351262 0.01565 37.592)","surfaceOverlay":"oklch(0.401111 0.014308 34.896)","text":"oklch(0.990339 0.008411 325.64)","textMuted":"oklch(0.654017 0.009505 13.287)","border":"oklch(0.44099 0.040202 48.807)","input":"oklch(0.503003 0.045721 49.44)","focus":"oklch(0.762174 0.124117 52.082)","accent":"oklch(0.762174 0.124117 52.082)","accentForeground":"oklch(0.222003 0.03479 328.979)","secondary":"oklch(0.361499 0.044052 49.515)","secondaryForeground":"oklch(0.990339 0.008411 325.64)","muted":"oklch(0.322144 0.03574 48.309)","mutedForeground":"oklch(0.692479 0.015227 30.963)","placeholder":"oklch(0.723533 0.008741 4.515)","iconMuted":"oklch(0.654017 0.009505 13.287)","error":"oklch(0.655108 0.221148 23.473)","errorForeground":"oklch(0.702184 0.189226 22.228)","errorSurface":"oklch(0.310955 0.059624 24.334)","warning":"oklch(0.772406 0.172798 65.367)","warningForeground":"oklch(0.829017 0.171221 81.038)","warningSurface":"oklch(0.339137 0.055638 66.911)","update":"oklch(0.762174 0.124117 52.082)","updateForeground":"oklch(0.841456 0.079585 53.521)","updateSurface":"oklch(0.426749 0.057547 50.618)","accentSurface":"oklch(0.416048 0.055354 50.484)","accentSurfaceForeground":"oklch(0.990339 0.008411 325.64)","codeBackground":"oklch(0.299662 0.017229 39.973)","codeForeground":"oklch(0.990339 0.008411 325.64)","messageAction":"oklch(0.747955 0.135578 29.432)","messageActionForeground":"oklch(0.222003 0.03479 328.979)","sidebar":"oklch(0.293349 0.029554 46.882)","sidebarForeground":"oklch(0.990339 0.008411 325.64)","sidebarMutedForeground":"oklch(0.691874 0.012538 24.638)","sidebarControlSurface":"oklch(0.420227 0.022893 43.226)","sidebarRowHover":"oklch(0.356163 0.042933 49.385)","sidebarRowActive":"oklch(0.396617 0.051353 50.201)","sidebarRowSelected":"oklch(0.416477 0.055442 50.489)","sidebarBorder":"oklch(0.560372 0.016998 36.179)","toolbarBorder":"oklch(0.442681 0.0608 50.795)"}}},"grove":{"appearance":"light","colors":{"canvas":"oklch(0.972369 0.005497 157.15)","surface":"oklch(0.972369 0.005497 157.15)","surfaceRaised":"oklch(0.949276 0.004496 159.002)","surfaceOverlay":"oklch(0.932695 0.003778 160.944)","text":"oklch(0.222003 0.03479 328.979)","textMuted":"oklch(0.540472 0.014944 326.176)","border":"oklch(0.864831 0.01312 167.255)","input":"oklch(0.829746 0.016084 168.234)","focus":"oklch(0.523295 0.112292 158.089)","accent":"oklch(0.523295 0.112292 158.089)","accentForeground":"oklch(0.990339 0.008411 325.64)","secondary":"oklch(0.936464 0.014601 163.554)","secondaryForeground":"oklch(0.222003 0.03479 328.979)","muted":"oklch(0.945455 0.012308 162.879)","mutedForeground":"oklch(0.527266 0.012309 320.683)","placeholder":"oklch(0.529681 0.01551 326.299)","iconMuted":"oklch(0.540472 0.014944 326.176)","error":"oklch(0.637823 0.237287 25.436)","errorForeground":"oklch(0.509494 0.208583 28.513)","errorSurface":"oklch(0.936968 0.014243 26.295)","warning":"oklch(0.772406 0.172798 65.367)","warningForeground":"oklch(0.545036 0.155019 45.359)","warningSurface":"oklch(0.953175 0.02009 93.379)","update":"oklch(0.523295 0.112292 158.089)","updateForeground":"oklch(0.388012 0.080082 158.768)","updateSurface":"oklch(0.900411 0.02384 164.795)","accentSurface":"oklch(0.909438 0.021521 164.612)","accentSurfaceForeground":"oklch(0.222003 0.03479 328.979)","codeBackground":"oklch(0.955888 0.004783 158.391)","codeForeground":"oklch(0.222003 0.03479 328.979)","messageAction":"oklch(0.535028 0.106403 77.549)","messageActionForeground":"oklch(0.990339 0.008411 325.64)","sidebar":"oklch(0.936464 0.014601 163.554)","sidebarForeground":"oklch(0.222003 0.03479 328.979)","sidebarMutedForeground":"oklch(0.515606 0.011938 318.897)","sidebarControlSurface":"oklch(0.88585 0.011734 166.331)","sidebarRowHover":"oklch(0.886676 0.027374 164.983)","sidebarRowActive":"oklch(0.85335 0.03597 165.158)","sidebarRowSelected":"oklch(0.836654 0.040284 165.149)","sidebarBorder":"oklch(0.860274 0.010287 168.339)","toolbarBorder":"oklch(0.909438 0.021521 164.612)"},"variants":{"dark":{"canvas":"oklch(0.260865 0.02152 162.75)","surface":"oklch(0.260865 0.02152 162.75)","surfaceRaised":"oklch(0.363192 0.016572 165.32)","surfaceOverlay":"oklch(0.411828 0.014378 166.627)","text":"oklch(0.990339 0.008411 325.64)","textMuted":"oklch(0.666747 0.004239 187.292)","border":"oklch(0.457475 0.044046 160.971)","input":"oklch(0.519849 0.049896 160.863)","focus":"oklch(0.796228 0.133058 157.319)","accent":"oklch(0.796228 0.133058 157.319)","accentForeground":"oklch(0.222003 0.03479 328.979)","secondary":"oklch(0.380487 0.048313 159.608)","secondaryForeground":"oklch(0.990339 0.008411 325.64)","muted":"oklch(0.339728 0.039456 160.274)","mutedForeground":"oklch(0.715427 0.010896 171.428)","placeholder":"oklch(0.739243 0.002222 223.225)","iconMuted":"oklch(0.666747 0.004239 187.292)","error":"oklch(0.655108 0.221148 23.473)","errorForeground":"oklch(0.704237 0.187511 22.228)","errorSurface":"oklch(0.312773 0.02923 32.121)","warning":"oklch(0.772406 0.172798 65.367)","warningForeground":"oklch(0.829017 0.171221 81.038)","warningSurface":"oklch(0.345524 0.046882 99.736)","update":"oklch(0.796228 0.133058 157.319)","updateForeground":"oklch(0.86276 0.089288 159.704)","updateSurface":"oklch(0.448116 0.062637 158.86)","accentSurface":"oklch(0.437021 0.060312 158.962)","accentSurfaceForeground":"oklch(0.990339 0.008411 325.64)","codeBackground":"oklch(0.312979 0.018942 164.082)","codeForeground":"oklch(0.990339 0.008411 325.64)","messageAction":"oklch(0.791603 0.129713 83.299)","messageActionForeground":"oklch(0.222003 0.03479 328.979)","sidebar":"oklch(0.309925 0.032827 160.944)","sidebarForeground":"oklch(0.990339 0.008411 325.64)","sidebarMutedForeground":"oklch(0.711387 0.007643 175.89)","sidebarControlSurface":"oklch(0.432727 0.024549 163.654)","sidebarRowHover":"oklch(0.374959 0.047124 159.686)","sidebarRowActive":"oklch(0.41688 0.056069 159.165)","sidebarRowSelected":"oklch(0.437466 0.060406 158.958)","sidebarBorder":"oklch(0.569253 0.015933 167.062)","toolbarBorder":"oklch(0.464636 0.066083 158.72)"}}},"iris":{"appearance":"light","colors":{"canvas":"oklch(0.976531 0.003855 303.226)","surface":"oklch(0.976531 0.003855 303.226)","surfaceRaised":"oklch(0.953326 0.004536 307.676)","surfaceOverlay":"oklch(0.936665 0.005041 310.132)","text":"oklch(0.222003 0.03479 328.979)","textMuted":"oklch(0.543042 0.018894 325.652)","border":"oklch(0.869608 0.018226 303.859)","input":"oklch(0.834773 0.023405 303.676)","focus":"oklch(0.525348 0.15373 294.176)","accent":"oklch(0.525348 0.15373 294.176)","accentForeground":"oklch(0.990339 0.008411 325.64)","secondary":"oklch(0.941387 0.014687 300.474)","secondaryForeground":"oklch(0.222003 0.03479 328.979)","muted":"oklch(0.950194 0.011956 300.733)","mutedForeground":"oklch(0.529955 0.022319 321.556)","placeholder":"oklch(0.532177 0.019333 325.784)","iconMuted":"oklch(0.543042 0.018894 325.652)","error":"oklch(0.637823 0.237287 25.436)","errorForeground":"oklch(0.509494 0.208583 28.513)","errorSurface":"oklch(0.941043 0.019582 4.235)","warning":"oklch(0.772406 0.172798 65.367)","warningForeground":"oklch(0.549154 0.156188 45.359)","warningSurface":"oklch(0.957054 0.016197 69.932)","update":"oklch(0.525348 0.15373 294.176)","updateForeground":"oklch(0.389926 0.10825 294.547)","updateSurface":"oklch(0.90602 0.025754 299.867)","accentSurface":"oklch(0.914882 0.022965 299.986)","accentSurfaceForeground":"oklch(0.222003 0.03479 328.979)","codeBackground":"oklch(0.95997 0.004338 306.542)","codeForeground":"oklch(0.222003 0.03479 328.979)","messageAction":"oklch(0.516084 0.185229 340.776)","messageActionForeground":"oklch(0.990339 0.008411 325.64)","sidebar":"oklch(0.941387 0.014687 300.474)","sidebarForeground":"oklch(0.222003 0.03479 328.979)","sidebarMutedForeground":"oklch(0.518417 0.023683 320.681)","sidebarControlSurface":"oklch(0.890512 0.0155 303.803)","sidebarRowHover":"oklch(0.892522 0.030022 299.704)","sidebarRowActive":"oklch(0.85971 0.040501 299.36)","sidebarRowSelected":"oklch(0.843236 0.045818 299.198)","sidebarBorder":"oklch(0.864805 0.015938 305.371)","toolbarBorder":"oklch(0.914882 0.022965 299.986)"},"variants":{"dark":{"canvas":"oklch(0.225975 0.031062 293.741)","surface":"oklch(0.225975 0.031062 293.741)","surfaceRaised":"oklch(0.335291 0.026008 296.394)","surfaceOverlay":"oklch(0.386739 0.024023 297.509)","text":"oklch(0.990339 0.008411 325.64)","textMuted":"oklch(0.640465 0.016197 304.171)","border":"oklch(0.40874 0.058536 295.893)","input":"oklch(0.46756 0.065775 296.265)","focus":"oklch(0.671712 0.169136 293.929)","accent":"oklch(0.671712 0.169136 293.929)","accentForeground":"oklch(0.222003 0.03479 328.979)","secondary":"oklch(0.325405 0.063614 294.23)","secondaryForeground":"oklch(0.990339 0.008411 325.64)","muted":"oklch(0.291515 0.05276 294.209)","mutedForeground":"oklch(0.663321 0.025932 301.862)","placeholder":"oklch(0.706249 0.014508 306.607)","iconMuted":"oklch(0.640465 0.016197 304.171)","error":"oklch(0.655108 0.221148 23.473)","errorForeground":"oklch(0.702184 0.189226 22.228)","errorSurface":"oklch(0.291658 0.054707 352.238)","warning":"oklch(0.772406 0.172798 65.367)","warningForeground":"oklch(0.829017 0.171221 81.038)","warningSurface":"oklch(0.318952 0.033845 51.646)","update":"oklch(0.671712 0.169136 293.929)","updateForeground":"oklch(0.785032 0.108439 296.344)","updateSurface":"oklch(0.381668 0.081286 294.195)","accentSurface":"oklch(0.372436 0.07841 294.204)","accentSurfaceForeground":"oklch(0.990339 0.008411 325.64)","codeBackground":"oklch(0.281873 0.028308 295.193)","codeForeground":"oklch(0.990339 0.008411 325.64)","messageAction":"oklch(0.789904 0.130063 337.621)","messageActionForeground":"oklch(0.222003 0.03479 328.979)","sidebar":"oklch(0.266743 0.044689 294.138)","sidebarForeground":"oklch(0.990339 0.008411 325.64)","sidebarMutedForeground":"oklch(0.668773 0.021522 302.949)","sidebarControlSurface":"oklch(0.399977 0.035678 297.031)","sidebarRowHover":"oklch(0.320808 0.062152 294.23)","sidebarRowActive":"oklch(0.355677 0.073167 294.217)","sidebarRowSelected":"oklch(0.372806 0.078525 294.203)","sidebarBorder":"oklch(0.545895 0.027522 299.871)","toolbarBorder":"oklch(0.395417 0.085554 294.182)"}}},"ocean":{"appearance":"light","colors":{"canvas":"oklch(0.974199 0.002856 241.597)","surface":"oklch(0.974199 0.002856 241.597)","surfaceRaised":"oklch(0.951058 0.002962 258.339)","surfaceOverlay":"oklch(0.934442 0.003181 269.1)","text":"oklch(0.222003 0.03479 328.979)","textMuted":"oklch(0.541555 0.017468 323.531)","border":"oklch(0.867646 0.013482 252.362)","input":"oklch(0.832939 0.017389 252.598)","focus":"oklch(0.536684 0.120219 247.01)","accent":"oklch(0.536684 0.120219 247.01)","accentForeground":"oklch(0.990339 0.008411 325.64)","secondary":"oklch(0.939254 0.01193 241.729)","secondaryForeground":"oklch(0.222003 0.03479 328.979)","muted":"oklch(0.948004 0.009649 241.695)","mutedForeground":"oklch(0.528741 0.01828 313.823)","placeholder":"oklch(0.530733 0.01795 323.79)","iconMuted":"oklch(0.541555 0.017468 323.531)","error":"oklch(0.637823 0.237287 25.436)","errorForeground":"oklch(0.509494 0.208583 28.513)","errorSurface":"oklch(0.938747 0.016377 7.186)","warning":"oklch(0.772406 0.172798 65.367)","warningForeground":"oklch(0.546927 0.155556 45.359)","warningSurface":"oklch(0.954846 0.016009 81.731)","update":"oklch(0.536684 0.120219 247.01)","updateForeground":"oklch(0.397497 0.084999 246.523)","updateSurface":"oklch(0.904165 0.021144 241.874)","accentSurface":"oklch(0.91295 0.018827 241.836)","accentSurfaceForeground":"oklch(0.222003 0.03479 328.979)","codeBackground":"oklch(0.957684 0.002906 253.68)","codeForeground":"oklch(0.222003 0.03479 328.979)","messageAction":"oklch(0.493961 0.08175 201.584)","messageActionForeground":"oklch(0.990339 0.008411 325.64)","sidebar":"oklch(0.939254 0.01193 241.729)","sidebarForeground":"oklch(0.222003 0.03479 328.979)","sidebarMutedForeground":"oklch(0.517366 0.018944 311.433)","sidebarControlSurface":"oklch(0.888479 0.011475 251.638)","sidebarRowHover":"oklch(0.890798 0.024681 241.933)","sidebarRowActive":"oklch(0.858363 0.033325 242.089)","sidebarRowSelected":"oklch(0.842113 0.037689 242.174)","sidebarBorder":"oklch(0.862823 0.011384 256.926)","toolbarBorder":"oklch(0.91295 0.018827 241.836)"},"variants":{"dark":{"canvas":"oklch(0.242641 0.024125 250.573)","surface":"oklch(0.242641 0.024125 250.573)","surfaceRaised":"oklch(0.348439 0.019942 253.696)","surfaceOverlay":"oklch(0.398517 0.018232 255.72)","text":"oklch(0.990339 0.008411 325.64)","textMuted":"oklch(0.652227 0.01149 273.31)","border":"oklch(0.438653 0.039496 245.44)","input":"oklch(0.500905 0.043574 244.781)","focus":"oklch(0.758933 0.105833 241.548)","accent":"oklch(0.758933 0.105833 241.548)","accentForeground":"oklch(0.222003 0.03479 328.979)","secondary":"oklch(0.358725 0.043145 244.911)","secondaryForeground":"oklch(0.990339 0.008411 325.64)","muted":"oklch(0.319287 0.036766 246.065)","mutedForeground":"oklch(0.691936 0.016294 261.588)","placeholder":"oklch(0.721641 0.010192 281.271)","iconMuted":"oklch(0.652227 0.01149 273.31)","error":"oklch(0.655108 0.221148 23.473)","errorForeground":"oklch(0.702184 0.189226 22.228)","errorSurface":"oklch(0.298933 0.036443 350.094)","warning":"oklch(0.772406 0.172798 65.367)","warningForeground":"oklch(0.829017 0.171221 81.038)","warningSurface":"oklch(0.329449 0.028712 84.495)","update":"oklch(0.758933 0.105833 241.548)","updateForeground":"oklch(0.840844 0.069217 240.151)","updateSurface":"oklch(0.424017 0.053575 243.695)","accentSurface":"oklch(0.413315 0.051874 243.855)","accentSurfaceForeground":"oklch(0.990339 0.008411 325.64)","codeBackground":"oklch(0.29661 0.021883 251.968)","codeForeground":"oklch(0.990339 0.008411 325.64)","messageAction":"oklch(0.793363 0.105022 199.893)","messageActionForeground":"oklch(0.222003 0.03479 328.979)","sidebar":"oklch(0.290387 0.032043 247.274)","sidebarForeground":"oklch(0.990339 0.008411 325.64)","sidebarMutedForeground":"oklch(0.69099 0.01395 266.424)","sidebarControlSurface":"oklch(0.417822 0.02535 250.162)","sidebarRowHover":"oklch(0.353381 0.042285 245.043)","sidebarRowActive":"oklch(0.393878 0.048778 244.179)","sidebarRowSelected":"oklch(0.413744 0.051943 243.848)","sidebarBorder":"oklch(0.55859 0.019001 256.223)","toolbarBorder":"oklch(0.439946 0.0561 243.479)"}}},"t3-chat":{"appearance":"light","colors":{"canvas":"oklch(0.982446 0.010114 325.653)","surface":"oklch(0.971835 0.012884 321.894)","surfaceRaised":"oklch(0.988235 0.005049 325.615)","surfaceOverlay":"oklch(1 0 0)","text":"oklch(0.325698 0.116116 325.037)","textMuted":"oklch(0.494754 0.190937 354.544)","border":"oklch(0.923531 0.021247 328.096)","input":"oklch(0.851713 0.055822 336.6)","focus":"oklch(0.591646 0.217985 0.584)","accent":"oklch(0.591646 0.217985 0.584)","accentForeground":"oklch(1 0 0)","secondary":"oklch(0.869588 0.06751 334.899)","secondaryForeground":"oklch(0.444777 0.134061 324.799)","muted":"oklch(0.802407 0.090963 345.892)","mutedForeground":"oklch(0.428932 0.163929 354.332)","placeholder":"oklch(0.549927 0.090215 323.149)","iconMuted":"oklch(0.494754 0.190937 354.544)","error":"oklch(0.627117 0.248974 7.734)","errorForeground":"oklch(0.458704 0.169677 3.815)","errorSurface":"oklch(0.942787 0.032076 344.963)","warning":"oklch(0.76859 0.164659 70.08)","warningForeground":"oklch(0.54612 0.143036 48.949)","warningSurface":"oklch(0.962901 0.015297 48.56)","update":"oklch(0.591646 0.217985 0.584)","updateForeground":"oklch(0.494754 0.190937 354.544)","updateSurface":"oklch(0.930264 0.036194 341.45)","accentSurface":"oklch(0.939552 0.024286 321.664)","accentSurfaceForeground":"oklch(0.396296 0.025134 285.196)","codeBackground":"oklch(0.953855 0.019695 315.668)","codeForeground":"oklch(0.445128 0.13005 307.026)","messageAction":"oklch(0.591646 0.217985 0.584)","messageActionForeground":"oklch(1 0 0)","sidebar":"oklch(0.928886 0.031178 322.592)","sidebarForeground":"oklch(0.396296 0.025134 285.196)","sidebarMutedForeground":"oklch(0.494754 0.190937 354.544)","sidebarControlSurface":"oklch(0.978851 0.001321 106.424)","sidebarRowHover":"oklch(0.978851 0.001321 106.424)","sidebarRowActive":"oklch(0.978851 0.001321 106.424)","sidebarRowSelected":"oklch(0.978851 0.001321 106.424)","sidebarBorder":"oklch(0.938313 0.002552 48.717)","toolbarBorder":"oklch(0.856784 0.082879 328.911)"},"variants":{"dark":{"canvas":"oklch(0.22813 0.020366 307.469)","surface":"oklch(0.267101 0.02016 311.799)","surfaceRaised":"oklch(0.279864 0.021572 309.532)","surfaceOverlay":"oklch(0.154761 0.01316 338.901)","text":"oklch(0.980735 0.004092 301.426)","textMuted":"oklch(0.880303 0.03077 342.696)","border":"oklch(0.266943 0.015262 302.425)","input":"oklch(0.266817 0.02897 344.461)","focus":"oklch(0.591646 0.217985 0.584)","accent":"oklch(0.460685 0.185347 4.099)","accentForeground":"oklch(0.901233 0.057189 343.694)","secondary":"oklch(0.313674 0.030572 310.061)","secondaryForeground":"oklch(0.848252 0.038248 307.961)","muted":"oklch(0.360924 0.021469 316.83)","mutedForeground":"oklch(0.880303 0.03077 342.696)","placeholder":"oklch(0.657087 0.028226 307.985)","iconMuted":"oklch(0.848252 0.038248 307.961)","error":"oklch(0.458704 0.169677 3.815)","errorForeground":"oklch(0.901233 0.057189 343.694)","errorSurface":"oklch(0.259022 0.04799 340.062)","warning":"oklch(0.76859 0.164659 70.08)","warningForeground":"oklch(0.836861 0.164422 84.429)","warningSurface":"oklch(0.321706 0.036256 60.806)","update":"oklch(0.460685 0.185347 4.099)","updateForeground":"oklch(0.901233 0.057189 343.694)","updateSurface":"oklch(0.256077 0.063004 342.914)","accentSurface":"oklch(0.364912 0.050794 308.491)","accentSurfaceForeground":"oklch(0.964695 0.009139 341.803)","codeBackground":"oklch(0.22813 0.020366 307.469)","codeForeground":"oklch(0.848703 0.064239 306.645)","messageAction":"oklch(0.460685 0.185347 4.099)","messageActionForeground":"oklch(0.901233 0.057189 343.694)","sidebar":"oklch(0.185778 0.019368 322.159)","sidebarForeground":"oklch(0.967434 0.001326 286.375)","sidebarMutedForeground":"oklch(0.880303 0.03077 342.696)","sidebarControlSurface":"oklch(0.23366 0.026081 338.196)","sidebarRowHover":"oklch(0.23366 0.026081 338.196)","sidebarRowActive":"oklch(0.23366 0.026081 338.196)","sidebarRowSelected":"oklch(0.23366 0.026081 338.196)","sidebarBorder":"oklch(0.269132 0.030766 351.067)","toolbarBorder":"oklch(0.266943 0.015262 302.425)"}}}};

const Theme = (() => {
  // ---- colour math (sRGB 0-255 <-> OKLCH), as in T3 Code
  const toLin = (c) => ((c /= 255) <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
  const fromLin = (c) => Math.round(Math.min(1, Math.max(0, c <= 0.0031308 ? c * 12.92 : 1.055 * c ** (1 / 2.4) - 0.055)) * 255);
  function rgbToOklch({ r, g, b }) {
    const [R, G, B] = [toLin(r), toLin(g), toLin(b)];
    const l = Math.cbrt(0.4122214708 * R + 0.5363325363 * G + 0.0514459929 * B);
    const m = Math.cbrt(0.2119034982 * R + 0.6806995451 * G + 0.1073969566 * B);
    const s = Math.cbrt(0.0883024619 * R + 0.2817188376 * G + 0.6299787005 * B);
    const L = 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s;
    const a = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
    const bb = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
    return { L, C: Math.hypot(a, bb), h: ((Math.atan2(bb, a) * 180) / Math.PI + 360) % 360 };
  }
  function oklchToLinear({ L, C, h }) {
    const hr = (h * Math.PI) / 180;
    const a = C * Math.cos(hr);
    const b = C * Math.sin(hr);
    const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
    const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
    const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
    return [4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s, -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s, -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s];
  }
  function gamut(c) {
    const ok = (C) => oklchToLinear({ ...c, C }).every((v) => v >= -0.0001 && v <= 1.0001);
    if (ok(c.C)) return c;
    let lo = 0;
    let hi = c.C;
    for (let i = 0; i < 24; i++) {
      const mid = (lo + hi) / 2;
      if (ok(mid)) lo = mid;
      else hi = mid;
    }
    return { ...c, C: lo };
  }
  function oklchToRgb(c) {
    const [r, g, b] = oklchToLinear(gamut(c));
    return { r: fromLin(r), g: fromLin(g), b: fromLin(b) };
  }
  const num = (v, p) => (Math.abs(v) < 10 ** -p / 2 ? 0 : v).toFixed(p).replace(/(?:\.0+|(\.[0-9]*?)0+)$/, "$1");
  const fmt = (c) => {
    c = gamut(c);
    return `oklch(${num(c.L, 5)} ${num(c.C, 5)} ${num(c.C < 5e-7 ? 0 : c.h, 2)})`;
  };
  const rgbStr = (rgb) => fmt(rgbToOklch(rgb));

  /** Parses #rgb, #rrggbb, rgb() and oklch() colours. Returns sRGB 0-255 or null. */
  function parse(v) {
    if (typeof v !== "string") return null;
    v = v.trim().toLowerCase();
    let m = v.match(/^#([0-9a-f]{3,8})$/);
    if (m) {
      let h = m[1];
      if (h.length <= 4) h = [...h].map((x) => x + x).join("");
      return { r: parseInt(h.slice(0, 2), 16), g: parseInt(h.slice(2, 4), 16), b: parseInt(h.slice(4, 6), 16) };
    }
    m = v.match(/^oklch\(\s*([\d.]+)(%?)\s+([\d.]+)\s+([\d.]+)/);
    if (m) return oklchToRgb({ L: +m[1] / (m[2] ? 100 : 1), C: +m[3], h: +m[4] });
    m = v.match(/^rgba?\(\s*([\d.]+)[\s,]+([\d.]+)[\s,]+([\d.]+)/);
    if (m) return { r: +m[1], g: +m[2], b: +m[3] };
    return null;
  }
  const lum = ({ r, g, b }) => {
    const f = (c) => ((c /= 255) <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
    return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
  };
  const contrast = (a, b) => {
    const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p);
    return (x + 0.05) / (y + 0.05);
  };
  const mix = (a, b, t) => ({ r: a.r + (b.r - a.r) * t, g: a.g + (b.g - a.g) * t, b: a.b + (b.b - a.b) * t });

  function solveL(base, against, min, dir) {
    let lo = dir === "lighter" ? base.L : 0;
    let hi = dir === "lighter" ? 1 : base.L;
    if (contrast(oklchToRgb(base), against) >= min) return base;
    for (let i = 0; i < 18; i++) {
      const mid = (lo + hi) / 2;
      const ok = contrast(oklchToRgb({ ...base, L: mid }), against) >= min;
      if (ok === (dir === "lighter")) hi = mid;
      else lo = mid;
    }
    return { ...base, L: dir === "lighter" ? hi : lo };
  }
  const LIGHT_FG = { r: 255, g: 250, b: 255 };
  const DARK_FG = { r: 36, g: 21, b: 35 };
  function readableFg(bg) {
    const l = contrast(bg, LIGHT_FG);
    const d = contrast(bg, DARK_FG);
    if (Math.max(l, d) >= 4.5) return l >= d ? LIGHT_FG : DARK_FG;
    return contrast(bg, { r: 255, g: 255, b: 255 }) >= contrast(bg, { r: 0, g: 0, b: 0 }) ? { r: 255, g: 255, b: 255 } : { r: 0, g: 0, b: 0 };
  }
  function readableText(bg, fg, amount, min) {
    const soft = mix(fg, bg, amount);
    if (contrast(soft, bg) >= min) return soft;
    let best = fg;
    let lo = 0;
    let hi = amount;
    for (let i = 0; i < 12; i++) {
      const t = (lo + hi) / 2;
      const c = mix(fg, bg, t);
      if (contrast(c, bg) >= min) {
        best = c;
        lo = t;
      } else hi = t;
    }
    return best;
  }
  const mutedText = (bg, fg) => readableText(bg, fg, 1, lum(bg) < 0.179 ? 5.082 : 4.705);

  function statusColors(canvas) {
    const dark = lum(canvas) < 0.179;
    const std = dark
      ? { error: "#fb414a", errorForeground: "#ff6467", warning: "#fe9a00", warningForeground: "#ffb900" }
      : { error: "#fb2c36", errorForeground: "#c10007", warning: "#fe9a00", warningForeground: "#bb4d00" };
    const surf = (v) => mix(canvas, parse(v), dark ? 0.16 : 0.08);
    const on = (v, s) => fmt(solveL(rgbToOklch(parse(v)), s, 4.6, dark ? "lighter" : "darker"));
    const es = surf(std.error);
    const ws = surf(std.warning);
    return {
      error: rgbStr(parse(std.error)),
      errorForeground: on(std.errorForeground, es),
      errorSurface: rgbStr(es),
      warning: rgbStr(parse(std.warning)),
      warningForeground: on(std.warningForeground, ws),
      warningSurface: rgbStr(ws),
    };
  }

  /** T3 Code's createVividThemeColors: a full palette from a canvas and an accent. */
  function vivid(canvasValue, accentValue) {
    const canvasRgb = parse(canvasValue) || { r: 10, g: 10, b: 10 };
    const accentRgb = parse(accentValue) || { r: 52, g: 107, b: 241 };
    const canvas = rgbToOklch(canvasRgb);
    const accent = rgbToOklch(accentRgb);
    const dark = lum(canvasRgb) < 0.179;
    const hue = accent.C < 0.02 ? canvas.h : accent.h;
    const tintC = Math.min(0.045, Math.max(0.008, accent.C * 0.22));
    const step = dark ? 1 : -1;
    const at = (dL, C = tintC) => ({ L: Math.min(0.98, Math.max(0.05, canvas.L + step * dL)), C, h: hue });
    const textBase = { L: dark ? 0.95 : 0.2, C: Math.min(0.035, accent.C * 0.25), h: hue };
    const textRgb = oklchToRgb(solveL(textBase, canvasRgb, 7, dark ? "lighter" : "darker"));
    const fgOn = (rgb) => fmt(solveL(textBase, rgb, 4.6, dark ? "lighter" : "darker"));
    const action = { L: Math.min(0.85, Math.max(0.35, accent.L + (dark ? 0.06 : -0.02))), C: Math.max(accent.C * 0.9, 0.06), h: (hue + 50) % 360 };
    const sidebar = at(0.045, tintC * 1.4);
    const surfaceRaised = at(0.05);
    const muted = at(dark ? 0.06 : 0.04, Math.min(0.06, accent.C * 0.35));
    const secondary = at(dark ? 0.1 : 0.06, Math.min(0.09, accent.C * 0.5));
    const accentSurface = at(dark ? 0.13 : 0.08, Math.min(0.11, accent.C * 0.55));
    const updateSurface = at(dark ? 0.14 : 0.09, Math.min(0.12, accent.C * 0.55));
    return {
      ...statusColors(canvasRgb),
      canvas: rgbStr(canvasRgb),
      toolbarBorder: fmt(at(dark ? 0.14 : 0.1, Math.min(0.08, accent.C * 0.4))),
      surface: fmt(at(0.015)),
      surfaceRaised: fmt(surfaceRaised),
      surfaceOverlay: fmt(at(0.075)),
      text: rgbStr(textRgb),
      textMuted: rgbStr(mutedText(canvasRgb, textRgb)),
      border: fmt(at(dark ? 0.16 : 0.12, Math.min(0.07, accent.C * 0.35))),
      input: fmt(at(dark ? 0.21 : 0.16, Math.min(0.08, accent.C * 0.4))),
      focus: rgbStr(accentRgb),
      accent: rgbStr(accentRgb),
      accentForeground: rgbStr(readableFg(accentRgb)),
      secondary: fmt(secondary),
      secondaryForeground: fgOn(oklchToRgb(secondary)),
      muted: fmt(muted),
      mutedForeground: rgbStr(readableText(oklchToRgb(muted), textRgb, 1, 4.6)),
      placeholder: rgbStr(readableText(oklchToRgb(surfaceRaised), textRgb, 1, 4.6)),
      iconMuted: rgbStr(mutedText(canvasRgb, textRgb)),
      update: rgbStr(accentRgb),
      updateForeground: fgOn(oklchToRgb(updateSurface)),
      updateSurface: fmt(updateSurface),
      accentSurface: fmt(accentSurface),
      accentSurfaceForeground: fgOn(oklchToRgb(accentSurface)),
      messageAction: fmt(action),
      messageActionForeground: rgbStr(readableFg(oklchToRgb(action))),
      codeBackground: fmt(at(0.035, tintC * 0.8)),
      codeForeground: rgbStr(textRgb),
      sidebar: fmt(sidebar),
      sidebarForeground: fgOn(oklchToRgb(sidebar)),
      sidebarMutedForeground: rgbStr(mutedText(oklchToRgb(sidebar), textRgb)),
      sidebarControlSurface: fmt(at(dark ? 0.1 : 0.07, tintC * 1.5)),
      sidebarRowHover: fmt(at(dark ? 0.08 : 0.06, Math.min(0.08, accent.C * 0.45))),
      sidebarRowActive: fmt(at(dark ? 0.12 : 0.09, Math.min(0.1, accent.C * 0.55))),
      sidebarRowSelected: fmt(at(dark ? 0.14 : 0.1, Math.min(0.11, accent.C * 0.6))),
      sidebarBorder: fmt(at(dark ? 0.17 : 0.12, Math.min(0.08, accent.C * 0.4))),
    };
  }

  const systemDark = () => !window.matchMedia || window.matchMedia("(prefers-color-scheme: dark)").matches;

  /** Resolves the theme the backend reported into { appearance, colors }. */
  function resolve(info) {
    const file = info && info.file && typeof info.file === "object" ? info.file : null;
    const id = (info && info.id) || "";
    if (file && (file.canvas || file.colors)) {
      const appearance = file.appearance === "light" ? "light" : "dark";
      const stock = T3_BUILTIN_THEMES["t3-code"];
      const base = file.canvas && file.accent ? vivid(file.canvas, file.accent) : appearance === "dark" ? stock.variants.dark : stock.colors;
      return { appearance, colors: { ...base, ...(file.colors || {}) } };
    }
    const builtin = T3_BUILTIN_THEMES[id.replace(/^t3-(?!code|chat)/, "")] || T3_BUILTIN_THEMES["t3-code"];
    const dark = id === "light" ? false : id === "dark" ? true : systemDark();
    return dark && builtin.variants.dark ? { appearance: "dark", colors: builtin.variants.dark } : { appearance: "light", colors: builtin.colors };
  }

  const VARS = {
    canvas: "--canvas", surface: "--surface", surfaceRaised: "--surface-raised", surfaceOverlay: "--surface-overlay",
    text: "--text", textMuted: "--text-muted", border: "--border", input: "--input", focus: "--focus",
    accent: "--accent", accentForeground: "--accent-fg", secondary: "--secondary", secondaryForeground: "--secondary-fg",
    muted: "--muted", mutedForeground: "--muted-fg", placeholder: "--placeholder", iconMuted: "--icon-muted",
    error: "--error", errorForeground: "--error-fg", errorSurface: "--error-surface",
    warning: "--warning", warningForeground: "--warning-fg", warningSurface: "--warning-surface",
    update: "--info", updateForeground: "--info-fg", updateSurface: "--info-surface",
    accentSurface: "--accent-surface", accentSurfaceForeground: "--accent-surface-fg",
    messageAction: "--qa", messageActionForeground: "--qa-fg",
    codeBackground: "--code-bg", codeForeground: "--code-fg",
    sidebar: "--sidebar", sidebarForeground: "--sidebar-fg", sidebarMutedForeground: "--sidebar-muted-fg",
    sidebarControlSurface: "--sidebar-control", sidebarRowHover: "--row-hover", sidebarRowActive: "--row-active",
    sidebarRowSelected: "--row-selected", sidebarBorder: "--sidebar-border", toolbarBorder: "--toolbar-border",
  };

  function apply(info) {
    const { appearance, colors } = resolve(info);
    const root = document.documentElement;
    root.dataset.theme = appearance;
    root.style.colorScheme = appearance;
    for (const [role, cssVar] of Object.entries(VARS)) {
      const v = colors[role];
      if (typeof v === "string" && v.trim() && !/[;{}]/.test(v)) root.style.setProperty(cssVar, v.trim());
    }
    // Muted text solved against the overlay surface too, so dialogs, menus and
    // toasts keep the same contrast as the canvas.
    const overlay = parse(colors.surfaceOverlay);
    const text = parse(colors.text);
    if (overlay && text) root.style.setProperty("--text-muted-overlay", rgbStr(mutedText(overlay, text)));
    else root.style.removeProperty("--text-muted-overlay");
    const safeFont = (f) => typeof f === "string" && f.trim() && !/[;{}<>]/.test(f);
    if (info && safeFont(info.fontSans)) root.style.setProperty("--font-sans", `${info.fontSans}, var(--font-sans-stock)`);
    if (info && safeFont(info.fontMono)) root.style.setProperty("--font-mono", `${info.fontMono}, var(--font-mono-stock)`);
    return appearance;
  }

  return { apply, resolve, vivid };
})();

// macOS: T3 Code shows the Apple system font there, so the sans stack puts it first (styles.css).
if (/Mac/i.test(navigator.platform || navigator.userAgent || "")) document.documentElement.dataset.os = "mac";
