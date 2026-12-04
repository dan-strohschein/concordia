// Concordia Exporter: headless export. Our own code, MIT OR Apache-2.0.

#pragma once

#include "CoreMinimal.h"
#include "Commandlets/Commandlet.h"
#include "ConcordiaExportCommandlet.generated.h"

/**
 * Exports levels without the editor UI:
 * UnrealEditor-Cmd <Project>.uproject -run=ConcordiaExport -Levels=/Game/A,/Game/B -Out=<dir>
 *   [-IncludePlugins=PluginA,PluginB]
 */
UCLASS()
class CONCORDIAEXPORTEREDITOR_API UConcordiaExportCommandlet : public UCommandlet
{
	GENERATED_BODY()

public:
	UConcordiaExportCommandlet();

	/** Runs the Python export; 0 on success. */
	virtual int32 Main(const FString& Params) override;
};
