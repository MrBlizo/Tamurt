; Lists Tamurt under Windows Settings > Apps > Default apps, so it can be chosen for email links.
; Per user, like the installation itself. The Store package says the same in store/AppxManifest.xml.
!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr HKCU "Software\Classes\Tamurt.mailto" "" "Email address"
  WriteRegStr HKCU "Software\Classes\Tamurt.mailto" "FriendlyTypeName" "Email address"
  WriteRegStr HKCU "Software\Classes\Tamurt.mailto" "URL Protocol" ""
  WriteRegStr HKCU "Software\Classes\Tamurt.mailto\DefaultIcon" "" "$INSTDIR\${MAINBINARYNAME}.exe,0"
  WriteRegStr HKCU "Software\Classes\Tamurt.mailto\shell\open\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" "%1"'
  WriteRegStr HKCU "Software\Clients\Mail\Tamurt" "" "Tamurt"
  WriteRegStr HKCU "Software\Clients\Mail\Tamurt\DefaultIcon" "" "$INSTDIR\${MAINBINARYNAME}.exe,0"
  WriteRegStr HKCU "Software\Clients\Mail\Tamurt\shell\open\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe"'
  WriteRegStr HKCU "Software\Clients\Mail\Tamurt\Capabilities" "ApplicationName" "Tamurt"
  WriteRegStr HKCU "Software\Clients\Mail\Tamurt\Capabilities" "ApplicationDescription" "Mail, contacts, calendar and tasks in one app."
  WriteRegStr HKCU "Software\Clients\Mail\Tamurt\Capabilities" "ApplicationIcon" "$INSTDIR\${MAINBINARYNAME}.exe,0"
  WriteRegStr HKCU "Software\Clients\Mail\Tamurt\Capabilities\URLAssociations" "mailto" "Tamurt.mailto"
  WriteRegStr HKCU "Software\RegisteredApplications" "Tamurt" "Software\Clients\Mail\Tamurt\Capabilities"
  ; tell Windows that the list of apps changed
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  DeleteRegValue HKCU "Software\RegisteredApplications" "Tamurt"
  DeleteRegKey HKCU "Software\Clients\Mail\Tamurt"
  DeleteRegKey HKCU "Software\Classes\Tamurt.mailto"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'
!macroend
