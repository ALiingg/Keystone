; Keystone Windows Installer (NSIS 3.x + Modern UI 2)
; Per-user zero-UAC installation with silent /S /RELAUNCH auto-update support.

Unicode True

!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"

!ifndef PRODUCT_VERSION
  !define PRODUCT_VERSION "0.3.0"
!endif
!ifndef BINARY_PATH
  !define BINARY_PATH "..\..\target\release\keystone.exe"
!endif
!ifndef ICON_PATH
  !define ICON_PATH "..\..\resources\icons\icon.ico"
!endif
!ifndef README_PATH
  !define README_PATH "..\..\README.md"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "..\..\target\release\Keystone_${PRODUCT_VERSION}_x64-setup.exe"
!endif

!define PRODUCT_NAME "Keystone"
!define PRODUCT_PUBLISHER "ALiingg"
!define PRODUCT_WEB_SITE "https://github.com/ALiingg/Keystone"
!define UNINST_REG_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Keystone"

Name "${PRODUCT_NAME} ${PRODUCT_VERSION}"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\Keystone"
InstallDirRegKey HKCU "${UNINST_REG_KEY}" "InstallLocation"
RequestExecutionLevel user
ShowInstDetails show
ShowUnInstDetails show
SetCompressor /SOLID lzma

VIProductVersion "${PRODUCT_VERSION}.0"
VIAddVersionKey "ProductName" "${PRODUCT_NAME}"
VIAddVersionKey "CompanyName" "${PRODUCT_PUBLISHER}"
VIAddVersionKey "FileDescription" "${PRODUCT_NAME} Setup (${PRODUCT_VERSION})"
VIAddVersionKey "FileVersion" "${PRODUCT_VERSION}"
VIAddVersionKey "ProductVersion" "${PRODUCT_VERSION}"
VIAddVersionKey "LegalCopyright" "Copyright (c) ${PRODUCT_PUBLISHER}"

; Modern UI 2 settings
!define MUI_ABORTWARNING
!define MUI_ICON "${ICON_PATH}"
!define MUI_UNICON "${ICON_PATH}"
!define MUI_FINISHPAGE_RUN "$INSTDIR\keystone.exe"
!define MUI_FINISHPAGE_RUN_TEXT "立即启动 Keystone / Launch Keystone"

; Installer Pages
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

; Uninstaller Pages
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

; Languages (Simplified Chinese first for Chinese Windows locales, plus English)
!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "English"

Section "!Keystone 核心程序 (必需)" SecCore
  SectionIn RO

  ; Gracefully terminate any running Keystone instance before replacing binary
  nsExec::ExecToLog 'taskkill /F /IM keystone.exe'
  Pop $0
  Sleep 450

  SetOutPath "$INSTDIR"
  File "/oname=keystone.exe" "${BINARY_PATH}"
  File "/oname=README.md" "${README_PATH}"

  WriteUninstaller "$INSTDIR\uninstall.exe"

  ; Start Menu Shortcuts
  CreateDirectory "$SMPROGRAMS\${PRODUCT_NAME}"
  CreateShortCut "$SMPROGRAMS\${PRODUCT_NAME}\${PRODUCT_NAME}.lnk" "$INSTDIR\keystone.exe" "" "$INSTDIR\keystone.exe" 0
  CreateShortCut "$SMPROGRAMS\${PRODUCT_NAME}\卸载 ${PRODUCT_NAME}.lnk" "$INSTDIR\uninstall.exe" "" "$INSTDIR\uninstall.exe" 0

  ; Register in Windows Apps & Features (HKCU)
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0

  WriteRegStr HKCU "${UNINST_REG_KEY}" "DisplayName" "${PRODUCT_NAME}"
  WriteRegStr HKCU "${UNINST_REG_KEY}" "DisplayVersion" "${PRODUCT_VERSION}"
  WriteRegStr HKCU "${UNINST_REG_KEY}" "Publisher" "${PRODUCT_PUBLISHER}"
  WriteRegStr HKCU "${UNINST_REG_KEY}" "URLInfoAbout" "${PRODUCT_WEB_SITE}"
  WriteRegStr HKCU "${UNINST_REG_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_REG_KEY}" "DisplayIcon" "$INSTDIR\keystone.exe,0"
  WriteRegStr HKCU "${UNINST_REG_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINST_REG_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINST_REG_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_REG_KEY}" "NoRepair" 1
  WriteRegDWORD HKCU "${UNINST_REG_KEY}" "EstimatedSize" "$0"
SectionEnd

Section "创建桌面快捷方式 / Desktop Shortcut" SecDesktop
  CreateShortCut "$DESKTOP\${PRODUCT_NAME}.lnk" "$INSTDIR\keystone.exe" "" "$INSTDIR\keystone.exe" 0
SectionEnd

Function .onInstSuccess
  ; Support silent auto-update relaunch (`Keystone_x.y.z_x64-setup.exe /S /RELAUNCH /D=...`)
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/RELAUNCH" $R1
  ${IfNot} ${Errors}
    Exec '"$INSTDIR\keystone.exe" --updated'
  ${EndIf}
FunctionEnd

Section "Uninstall"
  nsExec::ExecToLog 'taskkill /F /IM keystone.exe'
  Pop $0
  Sleep 450

  Delete "$INSTDIR\keystone.exe"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$DESKTOP\${PRODUCT_NAME}.lnk"
  Delete "$SMPROGRAMS\${PRODUCT_NAME}\${PRODUCT_NAME}.lnk"
  Delete "$SMPROGRAMS\${PRODUCT_NAME}\卸载 ${PRODUCT_NAME}.lnk"
  RMDir "$SMPROGRAMS\${PRODUCT_NAME}"

  DeleteRegKey HKCU "${UNINST_REG_KEY}"
  ; Note: %APPDATA%\Keystone\vault.db is intentionally preserved to protect encrypted DPAPI credentials.
SectionEnd
