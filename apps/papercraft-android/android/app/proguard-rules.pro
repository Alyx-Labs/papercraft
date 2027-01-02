-keepclasseswithmembernames class * {
    native <methods>;
}

-keep class ink.papercraft.app.MainActivity {
    public void onRustBridgeReady();
    public int getSmallestScreenWidthDp();
    public void openDocumentPicker(java.lang.String, java.lang.String, boolean);
    public void openImagePicker();
    public void saveStagedDocument(java.lang.String, java.lang.String, java.lang.String);
    public void saveDocumentBytes(java.lang.String, java.lang.String, byte[]);
    public void printPdfBytes(java.lang.String, byte[], int, boolean);
    public void openExternalUrl(java.lang.String);
    public java.lang.String readClipboardText();
    public void writeClipboardText(java.lang.String);
    public void syncTextInputSession(long, java.lang.String, int, int, int);
    public void setFullscreen(boolean);
    public void setSystemBackEnabled(boolean);
    public void performDefaultSystemBack();
    public void openFolderPicker();
    public java.lang.String safVerifyTreeAccess(java.lang.String);
    public boolean safRefreshTree(java.lang.String);
    public long safAvailableBytes(java.lang.String);
    public java.lang.String safListEntries(java.lang.String, java.lang.String);
    public java.lang.String safReadFileToStage(java.lang.String, java.lang.String, java.lang.String, java.lang.String);
    public java.lang.String safWriteStagedFileAtomic(java.lang.String, java.lang.String, java.lang.String, java.lang.String);
    public java.lang.String safDeleteFile(java.lang.String, java.lang.String, java.lang.String);
    public java.lang.String safRenameFile(java.lang.String, java.lang.String, java.lang.String, java.lang.String, java.lang.String);
    public void safReleaseTreePermission(java.lang.String);
    public java.lang.String keystoreStoreSecret(java.lang.String, java.lang.String);
    public java.lang.String keystoreLoadSecret(java.lang.String);
    public java.lang.String keystoreDeleteSecret(java.lang.String);
}

-keep class com.google.androidgamesdk.** { *; }
