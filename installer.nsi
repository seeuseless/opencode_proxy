; rust_model_proxy NSIS 安装脚本（Rust 单文件 exe，仅 Windows）
; 由 GitHub Actions 编译：makensis /DVERSION=x.y.z installer.nsi
; 依赖工作目录下已准备好的：rust_model_proxy.exe、app.ico
Unicode true
!include "MUI2.nsh"

!ifndef VERSION
  !define VERSION "0.0.0"
!endif

!define APPNAME "rust_model_proxy"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APPNAME}"

Name "${APPNAME} ${VERSION}"
OutFile "dist\rust_model_proxy-Setup-${VERSION}.exe"
InstallDir "$LOCALAPPDATA\Programs\${APPNAME}"
InstallDirRegKey HKCU "Software\${APPNAME}" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ShowInstDetails show
ShowUninstDetails show

!define MUI_ICON "app.ico"
!define MUI_UNICON "app.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\rust_model_proxy.exe"
!define MUI_FINISHPAGE_RUN_TEXT "立即启动代理"
!define MUI_FINISHPAGE_RUN_NOTCHECKED

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"

; 结束正在运行的代理进程（按映像名匹配，不误杀其他进程）
!macro KillProxy
  nsExec::Exec "powershell -NoProfile -Command $\"Get-Process rust_model_proxy -ErrorAction SilentlyContinue | Stop-Process -Force$\""
!macroend

Section "安装"
  !insertmacro KillProxy

  SetOutPath "$INSTDIR"
  File "rust_model_proxy.exe"
  File "app.ico"

  WriteUninstaller "$INSTDIR\Uninstall.exe"

  WriteRegStr HKCU "Software\${APPNAME}" "InstallDir" "$INSTDIR"

  ; 开机自启动：登录时拉起代理（程序内托盘菜单也可开关）
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${APPNAME}" "$\"$INSTDIR\rust_model_proxy.exe$\""

  ; 开始菜单 + 桌面快捷方式
  CreateDirectory "$SMPROGRAMS\${APPNAME}"
  CreateShortcut "$SMPROGRAMS\${APPNAME}\启动 ${APPNAME}.lnk" "$INSTDIR\rust_model_proxy.exe" "" "$INSTDIR\app.ico"
  CreateShortcut "$SMPROGRAMS\${APPNAME}\卸载 ${APPNAME}.lnk" "$INSTDIR\Uninstall.exe"
  CreateShortcut "$DESKTOP\启动 ${APPNAME}.lnk" "$INSTDIR\rust_model_proxy.exe" "" "$INSTDIR\app.ico"

  ; 卸载信息（控制面板 / 设置-应用）
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "${APPNAME}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\app.ico"
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" "$\"$INSTDIR\Uninstall.exe$\""
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  !insertmacro KillProxy

  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${APPNAME}"
  DeleteRegKey HKCU "Software\${APPNAME}"

  Delete "$INSTDIR\rust_model_proxy.exe"
  Delete "$INSTDIR\app.ico"
  Delete "$INSTDIR\proxy.log"
  Delete "$INSTDIR\.session-id"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\${APPNAME}\*.lnk"
  RMDir "$SMPROGRAMS\${APPNAME}"
  Delete "$DESKTOP\启动 ${APPNAME}.lnk"

  DeleteRegKey HKCU "${UNINST_KEY}"
SectionEnd
