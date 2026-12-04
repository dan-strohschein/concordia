// Concordia Exporter: headless export through the plugin's Python package. Our own code,
// MIT OR Apache-2.0; written against Unreal's public API reference only.

#include "ConcordiaExportCommandlet.h"

#include "IPythonScriptPlugin.h"
#include "Misc/CommandLine.h"
#include "Misc/Parse.h"

DEFINE_LOG_CATEGORY_STATIC(LogConcordiaExport, Log, All);

namespace
{
	/** `Value` as a Python string literal. */
	FString PythonString(const FString& Value)
	{
		FString Escaped = Value.Replace(TEXT("\\"), TEXT("\\\\")).Replace(TEXT("'"), TEXT("\\'"));
		return TEXT("'") + Escaped + TEXT("'");
	}

	/** A comma-separated switch value as a Python list literal. */
	FString PythonList(const FString& CommaSeparated)
	{
		TArray<FString> Items;
		CommaSeparated.ParseIntoArray(Items, TEXT(","), true);
		TArray<FString> Quoted;
		for (const FString& Item : Items)
		{
			Quoted.Add(PythonString(Item.TrimStartAndEnd()));
		}
		return TEXT("[") + FString::Join(Quoted, TEXT(", ")) + TEXT("]");
	}
}

UConcordiaExportCommandlet::UConcordiaExportCommandlet()
{
	IsClient = false;
	IsEditor = true;
	IsServer = false;
	LogToConsole = true;
}

int32 UConcordiaExportCommandlet::Main(const FString& Params)
{
	FString Levels;
	FString Out;
	FString Plugins;
	if (!FParse::Value(*Params, TEXT("Levels="), Levels, false) || !FParse::Value(*Params, TEXT("Out="), Out, false))
	{
		UE_LOG(LogConcordiaExport, Error, TEXT("usage: -run=ConcordiaExport -Levels=/Game/A,/Game/B -Out=<dir> [-IncludePlugins=A,B]"));
		return 1;
	}
	FParse::Value(*Params, TEXT("IncludePlugins="), Plugins, false);
	IPythonScriptPlugin* Python = IPythonScriptPlugin::Get();
	if (Python == nullptr || !Python->IsPythonAvailable())
	{
		UE_LOG(LogConcordiaExport, Error, TEXT("the Python Editor Script Plugin is not available"));
		return 1;
	}
	const FString Command = FString::Printf(
		TEXT("import concordia_exporter.orchestrate as o; o.export_levels(%s, %s, include_plugins=%s, mode='commandlet')"),
		*PythonList(Levels), *PythonString(Out), *PythonList(Plugins));
	if (!Python->ExecPythonCommand(*Command))
	{
		UE_LOG(LogConcordiaExport, Error, TEXT("the export failed; see the Python errors above"));
		return 1;
	}
	UE_LOG(LogConcordiaExport, Display, TEXT("wrote %s"), *Out);
	return 0;
}
