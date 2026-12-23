Unicode true
!include MUI2.nsh
!include x64.nsh
!include WinVer.nsh
!include FileFunc.nsh
!include LogicLib.nsh
Var Atualizar
Name "Tela Extra"
OutFile "TelaExtra-Instalador.exe"
InstallDir "$PROGRAMFILES64\Tela Extra"
RequestExecutionLevel admin
SetCompressor /SOLID lzma
!define MUI_ICON "..\icone\icone.ico"
!define MUI_UNICON "..\icone\icone.ico"
!define CH "Software\Microsoft\Windows\CurrentVersion\Uninstall\TelaExtra"
!define MUI_FINISHPAGE_RUN "$INSTDIR\TelaExtra.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Abrir o Tela Extra"
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "PortugueseBR"
VIProductVersion "1.4.0.0"
VIAddVersionKey /LANG=1046 "ProductName" "Tela Extra"
VIAddVersionKey /LANG=1046 "CompanyName" "Bruno Brigido"
VIAddVersionKey /LANG=1046 "FileDescription" "Instalador do Tela Extra"
VIAddVersionKey /LANG=1046 "FileVersion" "1.4.0"
VIAddVersionKey /LANG=1046 "LegalCopyright" "Bruno Brigido"

Function .onInit
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastWin10}
    MessageBox MB_ICONSTOP "O Tela Extra precisa do Windows 10 ou 11 de 64 bits."
    Abort
  ${EndIf}
  SetRegView 64
  StrCpy $Atualizar 0
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/ATUALIZAR" $1
  ${IfNot} ${Errors}
    StrCpy $Atualizar 1
  ${EndIf}
FunctionEnd
Function un.onInit
  SetRegView 64
FunctionEnd

Section
  SetShellVarContext all
  ${If} $Atualizar == 1
    Sleep 2500 ; deixa o programa avisar os aparelhos e fechar sozinho
  ${EndIf}
  nsExec::Exec 'taskkill /F /IM TelaExtra.exe'
  nsExec::Exec '"$INSTDIR\adb.exe" kill-server'
  Sleep 500
  SetOutPath "$INSTDIR"
  ; O Windows (ou o antivirus) pode segurar o arquivo por alguns segundos
  ${For} $1 1 40
    ${IfNot} ${FileExists} "$INSTDIR\TelaExtra.exe"
      ${ExitFor}
    ${EndIf}
    Delete "$INSTDIR\TelaExtra.exe"
    ${If} ${FileExists} "$INSTDIR\TelaExtra.exe"
      Sleep 500
    ${EndIf}
  ${Next}
  File "/oname=TelaExtra.exe" "..\servidor\target\x86_64-pc-windows-gnu\release\telaextra.exe"
  SetOverwrite try ; o adb pode estar em uso por outro programa
  File "..\servidor\res\adb.exe"
  File "..\servidor\res\AdbWinApi.dll"
  File "..\servidor\res\AdbWinUsbApi.dll"
  SetOverwrite on
  File "..\android\TelaExtra.apk"
  File "LICENCAS.txt"
  CreateShortcut "$SMPROGRAMS\Tela Extra.lnk" "$INSTDIR\TelaExtra.exe"
  CreateShortcut "$DESKTOP\Tela Extra.lnk" "$INSTDIR\TelaExtra.exe"
  ; So aceita conexoes da propria rede local
  nsExec::Exec 'netsh advfirewall firewall delete rule name="Tela Extra"'
  nsExec::Exec 'netsh advfirewall firewall add rule name="Tela Extra" dir=in action=allow program="$INSTDIR\TelaExtra.exe" protocol=TCP localport=48620 remoteip=localsubnet profile=any'
  nsExec::Exec 'netsh advfirewall firewall add rule name="Tela Extra" dir=in action=allow program="$INSTDIR\TelaExtra.exe" protocol=UDP localport=48620 remoteip=localsubnet profile=any'
  WriteUninstaller "$INSTDIR\Desinstalar.exe"
  WriteRegStr HKLM "${CH}" "DisplayName" "Tela Extra"
  WriteRegStr HKLM "${CH}" "DisplayIcon" "$INSTDIR\TelaExtra.exe"
  WriteRegStr HKLM "${CH}" "DisplayVersion" "1.4.0"
  WriteRegStr HKLM "${CH}" "Publisher" "Bruno Brigido"
  WriteRegStr HKLM "${CH}" "UninstallString" '"$INSTDIR\Desinstalar.exe"'
  WriteRegDWORD HKLM "${CH}" "NoModify" 1
  WriteRegDWORD HKLM "${CH}" "NoRepair" 1
  ; Sempre reabre depois de atualizar, mesmo que alguma copia tenha falhado
  ${If} $Atualizar == 1
    Exec '"$INSTDIR\TelaExtra.exe"'
  ${EndIf}
SectionEnd

Section "Uninstall"
  SetShellVarContext all
  nsExec::Exec 'taskkill /F /IM TelaExtra.exe'
  nsExec::Exec '"$INSTDIR\adb.exe" kill-server'
  Sleep 800
  nsExec::Exec 'netsh advfirewall firewall delete rule name="Tela Extra"'
  Delete "$SMPROGRAMS\Tela Extra.lnk"
  Delete "$DESKTOP\Tela Extra.lnk"
  Delete "$INSTDIR\TelaExtra.exe"
  Delete "$INSTDIR\adb.exe"
  Delete "$INSTDIR\AdbWinApi.dll"
  Delete "$INSTDIR\AdbWinUsbApi.dll"
  Delete "$INSTDIR\TelaExtra.apk"
  Delete "$INSTDIR\LICENCAS.txt"
  Delete "$INSTDIR\atualizacao.exe"
  Delete "$INSTDIR\Desinstalar.exe"
  RMDir "$INSTDIR"
  ReadEnvStr $0 ProgramData
  RMDir /r "$0\TelaExtra"
  DeleteRegKey HKLM "${CH}"
SectionEnd
